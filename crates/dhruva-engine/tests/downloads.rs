// SPDX-License-Identifier: GPL-3.0-or-later
//! Download jobs in the engine: size check, queue, pause, resume, cancel,
//! unpack and commit into the Charts folder.

mod common;

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;

use std::collections::HashMap;
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use common::{FakeClock, config, open};
use dhruva_charts::ChartKind;
use dhruva_core::Bounds;
use dhruva_download::sources::{self, ArchiveKind, Format, Pack, Source, SourceList};
use dhruva_download::test_support::{Server, archives};
use dhruva_engine::downloads::{DownloadJob, JobPhase, PauseWhy};
use dhruva_engine::import::{SourceEntry, margin_bytes};
use dhruva_engine::{Engine, EngineConfig, EngineError, EngineEvent};
use image::{ImageFormat, Rgba, RgbaImage};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(20);

// ---- Fake free space, per library folder (tests run in parallel) ----

static FREE: Mutex<Option<HashMap<PathBuf, u64>>> = Mutex::new(None);

fn fake_free(p: &Path) -> io::Result<u64> {
    let g = FREE.lock().unwrap();
    Ok(g.as_ref()
        .and_then(|m| m.get(p).copied())
        .unwrap_or(1 << 40))
}

fn set_free(lib: &Path, bytes: u64) {
    FREE.lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(lib.to_path_buf(), bytes);
}

// ---- Fixtures ----

fn kap_bytes(dir: &Path, name: &str, west: f64) -> Vec<u8> {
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

fn mbtiles_bytes(dir: &Path) -> Vec<u8> {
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
fn kap_bundle(dir: &Path, archive: ArchiveKind) -> (Vec<u8>, u64) {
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

fn source(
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

fn pack(id: &str, name: &str, url: String) -> Pack {
    Pack {
        id: id.into(),
        name: name.into(),
        url,
        bytes: 1,
        unpacked_bytes: 1,
        edition: Some("2026-05-25".into()),
        bbox_deg: None,
        bbox_approx: false,
        region: Some("osm-baltic".into()),
    }
}

fn list(sources: Vec<Source>) -> SourceList {
    SourceList {
        schema: 1,
        list_version: 1,
        sources,
    }
}

struct Fx {
    dir: TempDir,
    clock: FakeClock,
    lib: PathBuf,
}

fn fx() -> Fx {
    let dir = TempDir::new().unwrap();
    let lib = dir.path().join("lib");
    Fx {
        dir,
        clock: FakeClock::new(),
        lib,
    }
}

impl Fx {
    fn cfg(&self) -> EngineConfig {
        let mut c = config(self.dir.path(), &self.clock);
        c.library_dirs = vec![self.lib.clone()];
        c.free_bytes_for_tests = Some(fake_free);
        c.download_http_for_tests = true;
        c
    }
    fn open(&self, l: &SourceList) -> Engine {
        let e = open(self.cfg());
        e.set_chart_sources_for_tests(Some(l.clone()));
        e
    }
    fn work_dirs(&self) -> Vec<String> {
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
fn wait_job(
    rx: &Receiver<EngineEvent>,
    seen: &mut Vec<EngineEvent>,
    id: &str,
    what: &str,
    pred: impl Fn(&DownloadJob) -> bool,
) -> DownloadJob {
    wait_job_for(rx, seen, id, WAIT, pred).unwrap_or_else(|| panic!("no {what} for {id}: {seen:?}"))
}

fn wait_job_for(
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

fn is_done(j: &DownloadJob) -> bool {
    j.phase == JobPhase::Done
}

fn job(e: &Engine, id: &str) -> DownloadJob {
    e.downloads()
        .into_iter()
        .find(|j| j.id == id)
        .unwrap_or_else(|| panic!("no job {id}"))
}

fn record(dir: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(dir.join(".dhruva-import")).unwrap()).unwrap()
}

fn charts_under(e: &Engine, dir: &Path, kind: ChartKind) -> usize {
    e.charts()
        .iter()
        .filter(|c| c.kind == kind && c.path.starts_with(dir))
        .count()
}

/// The KAP 7z pack served by a fresh server.
fn kap_fixture(f: &Fx) -> (Server, SourceList, u64, u64) {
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

// ---- Tests ----

#[test]
fn download_commits_pack() {
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let done = wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(done.done_bytes, len);
    assert_eq!(done.total_bytes, len);
    assert_eq!(done.source_id, "osm-kap");
    assert_eq!(done.pack_id, "baltic-kap");
    assert!(seen.contains(&EngineEvent::ChartsChanged), "{seen:?}");
    let phases: Vec<JobPhase> = seen
        .iter()
        .filter_map(|ev| match ev {
            EngineEvent::Download(j) if j.id == id => Some(j.phase.clone()),
            _ => None,
        })
        .collect();
    for p in [
        JobPhase::Queued,
        JobPhase::Downloading,
        JobPhase::Unpacking,
        JobPhase::Committing,
    ] {
        assert!(phases.contains(&p), "{p:?} missing in {phases:?}");
    }

    let folder = f.lib.join("OpenSeaMap Baltic");
    assert!(folder.join("a.kap").is_file());
    assert!(folder.join("sub/b.kap").is_file());
    assert!(folder.join("info.txt").is_file());
    assert!(!folder.join("readme.html").exists());
    let r = record(&folder);
    assert_eq!(r["source"], "download:osm-kap/baltic-kap");
    assert_eq!(r["length"], len);
    assert_eq!(r["edition"], "2026-05-25");
    assert_eq!(r["licence"], "Tiles CC BY-SA 2.0, data ODbL");
    assert_eq!(
        r["attribution"],
        "© OpenStreetMap contributors, © OpenSeaMap"
    );
    assert!(r["etag"].as_str().is_some_and(|t| !t.is_empty()), "{r}");
    assert!(r["last_modified"].as_str().is_some(), "{r}");
    assert!(r["imported_ms"].is_i64(), "{r}");
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 2);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());

    let installed = e.installed_packs();
    assert_eq!(installed.len(), 1, "{installed:?}");
    assert_eq!(installed[0].folder, folder);
    assert_eq!(installed[0].source_id, "osm-kap");
    assert_eq!(installed[0].pack_id, "baltic-kap");
    assert_eq!(installed[0].edition.as_deref(), Some("2026-05-25"));
    assert_eq!(installed[0].licence, "Tiles CC BY-SA 2.0, data ODbL");
    // The library list still reads the record (#81).
    let sets = e.library_sets();
    assert_eq!(sets[0].2.as_deref(), Some("download:osm-kap/baltic-kap"));
    drop(s);
}

#[test]
fn mbtiles_pack_commits() {
    let f = fx();
    let bytes = mbtiles_bytes(f.dir.path());
    let len = bytes.len() as u64;
    let s = Server::start(vec![("/baltic.mbtiles", bytes.clone())]);
    let l = list(vec![source(
        "osm-mbtiles",
        Format::Mbtiles,
        ArchiveKind::None,
        &["*.mbtiles"],
        vec![pack("baltic-mbtiles", "Baltic", s.url("/baltic.mbtiles"))],
    )]);
    let e = f.open(&l);
    let c = e.check_pack("osm-mbtiles", "baltic-mbtiles").unwrap();
    assert_eq!(c.length, len);
    assert_eq!(c.unpacked_bytes, len);
    // The file is moved, not copied: no second copy of it is needed.
    assert_eq!(c.need_bytes, len + margin_bytes(len));
    assert_eq!(c.dest_name, "OpenSeaMap Baltic");
    let rx = e.subscribe();
    let id = e
        .download_pack("osm-mbtiles", "baltic-mbtiles", false)
        .unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    let folder = f.lib.join("OpenSeaMap Baltic");
    assert_eq!(
        fs::read(folder.join("baltic-mbtiles.mbtiles")).unwrap(),
        bytes
    );
    assert_eq!(charts_under(&e, &folder, ChartKind::MbTiles), 1);
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn gshhg_pack_is_base_map() {
    let f = fx();
    let shp = include_bytes!("../../dhruva-charts/data/naturalearth/basemap_crude_10x10.shp");
    let shx = include_bytes!("../../dhruva-charts/data/naturalearth/basemap_crude_10x10.shx");
    let bytes = archives::zip(&[
        ("GSHHS_shp/c/GSHHS_c_L1.shp", shp),
        ("GSHHS_shp/c/GSHHS_c_L1.shx", shx),
        ("README.TXT", b"GSHHG"),
    ]);
    let s = Server::start(vec![("/gshhg.zip", bytes)]);
    let mut src = sources::bundled()
        .sources
        .into_iter()
        .find(|s| s.id == "gshhg")
        .unwrap();
    src.packs.truncate(1);
    src.packs[0].url = s.url("/gshhg.zip");
    let pack_id = src.packs[0].id.clone();
    let l = list(vec![src]);
    let e = f.open(&l);
    let rx = e.subscribe();
    let id = e.download_pack("gshhg", &pack_id, false).unwrap();
    let done = wait_job(&rx, &mut Vec::new(), &id, "Done or Failed", |j| {
        matches!(j.phase, JobPhase::Done | JobPhase::Failed(_))
    });
    assert_eq!(done.phase, JobPhase::Done, "{done:?}");
    let folder = e.installed_packs()[0].folder.clone();
    assert!(folder.join("basemap_crude_10x10.shp").is_file());
    assert_eq!(
        charts_under(&e, &folder, ChartKind::Basemap),
        1,
        "{:?}",
        e.charts()
    );
}

#[test]
fn check_pack_needs_and_fits() {
    let f = fx();
    let (s, l, len, kept) = kap_fixture(&f);
    let e = f.open(&l);
    let c = e.check_pack("osm-kap", "baltic-kap").unwrap();
    assert_eq!(c.length, len);
    assert_eq!(c.unpacked_bytes, kept);
    let need = len + kept + margin_bytes(kept);
    assert_eq!(c.need_bytes, need);
    assert_eq!(c.free_bytes, 1 << 40);
    assert!(c.fits);
    assert_eq!(c.dest_name, "OpenSeaMap Baltic");
    assert_eq!(c.replaces, None);

    set_free(&f.lib, need - 1);
    let c = e.check_pack("osm-kap", "baltic-kap").unwrap();
    assert!(!c.fits);
    assert_eq!(c.free_bytes, need - 1);
    let r = e.download_pack("osm-kap", "baltic-kap", false);
    match r {
        Err(EngineError::NoRoom {
            need_bytes,
            free_bytes,
        }) => {
            assert_eq!(need_bytes, need);
            assert_eq!(free_bytes, need - 1);
        }
        other => panic!("{other:?}"),
    }
    assert!(e.downloads().is_empty());
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());

    assert!(matches!(
        e.check_pack("osm-kap", "nope"),
        Err(EngineError::NotFound)
    ));
    // No server: no internet. A server error names the server.
    s.status("/baltic.7z", 500);
    assert!(
        matches!(
            e.check_pack("osm-kap", "baltic-kap"),
            Err(EngineError::Server(_))
        ),
        "{:?}",
        e.check_pack("osm-kap", "baltic-kap")
    );
    drop(s);
    assert!(matches!(
        e.check_pack("osm-kap", "baltic-kap"),
        Err(EngineError::NoInternet)
    ));
}

#[test]
fn check_pack_refuses_bad_header() {
    let f = fx();
    let bytes = archives::zip(&[("../evil.kap", b"x")]);
    let s = Server::start(vec![("/evil.zip", bytes)]);
    let l = list(vec![source(
        "osm-kap",
        Format::Kap,
        ArchiveKind::Zip,
        &["*.kap"],
        vec![pack("evil", "Evil", s.url("/evil.zip"))],
    )]);
    let e = f.open(&l);
    match e.check_pack("osm-kap", "evil") {
        Err(EngineError::BadArchive(m)) => assert!(m.contains("evil.kap"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        e.download_pack("osm-kap", "evil", false),
        Err(EngineError::BadArchive(_))
    ));
    assert!(f.work_dirs().is_empty());
}

#[test]
fn start_keeps_download_removes_staging() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let id = {
        let e = f.open(&l);
        let rx = e.subscribe();
        s.cut_plain_get_after(2000);
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        let j = wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
            matches!(j.phase, JobPhase::Paused(_))
        });
        assert_eq!(j.phase, JobPhase::Paused(PauseWhy::NoInternet));
        assert_eq!(j.done_bytes, 2000);
        id
    };
    // A killed unpack of this job left its staging folder.
    let staging = f.lib.join(format!(".importing-{id}"));
    fs::create_dir_all(staging.join("x")).unwrap();
    fs::write(staging.join("x/half.kap"), b"half").unwrap();

    let e = f.open(&l);
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
    assert_eq!(j.done_bytes, 2000);
    assert_eq!(j.source_id, "osm-kap");
    assert!(!staging.exists(), "the first scan removes staging");
    let dl = f.lib.join(format!(".download-{id}"));
    assert!(dl.join("job.json").is_file());
    assert_eq!(fs::metadata(dl.join("pack.part")).unwrap().len(), 2000);
    // Never resumed on its own.
    let rx = e.subscribe();
    assert!(
        wait_job_for(
            &rx,
            &mut Vec::new(),
            &id,
            Duration::from_millis(500),
            |_| true
        )
        .is_none()
    );
    assert_eq!(job(&e, &id).phase, JobPhase::Paused(PauseWhy::Restarted));
}

#[test]
fn pause_and_resume_across_restart() {
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let id = {
        let e = f.open(&l);
        let rx = e.subscribe();
        let mut seen = Vec::new();
        s.hold_plain_get_after(3000);
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        wait_job(&rx, &mut seen, &id, "progress", |j| {
            j.phase == JobPhase::Downloading && j.done_bytes > 0
        });
        e.pause_download(&id).unwrap();
        s.release();
        let j = wait_job(&rx, &mut seen, &id, "Paused", |j| {
            matches!(j.phase, JobPhase::Paused(_))
        });
        assert_eq!(j.phase, JobPhase::Paused(PauseWhy::User));
        // The rest may have arrived before the stop was seen.
        assert!(j.done_bytes >= 3000 && j.done_bytes <= len, "{j:?}");
        // Pausing again is fine.
        e.pause_download(&id).unwrap();
        id
    };
    let e = f.open(&l);
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
    assert!(j.done_bytes >= 3000, "{j:?}");
    assert_eq!(j.total_bytes, len);
    let served = s.bytes_served();
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    // Only the rest was fetched.
    assert!(s.bytes_served() - served <= len - j.done_bytes);
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap Baltic"), ChartKind::Bsb),
        2
    );
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert!(matches!(
        e.pause_download("no-such-job"),
        Err(EngineError::NotFound)
    ));
}

#[test]
fn cancel_removes_everything() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    // While it downloads.
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "progress", |j| j.done_bytes > 0);
    e.cancel_download(&id).unwrap();
    s.release();
    wait_job(
        &rx,
        &mut seen,
        &id,
        "cancelled",
        |j| matches!(&j.phase, JobPhase::Failed(m) if m == "Cancelled"),
    );
    assert!(e.downloads().is_empty(), "{:?}", e.downloads());
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert!(!f.lib.join("OpenSeaMap Baltic").exists());

    // A cancel during a stalled read that then fails: still cancelled,
    // not paused for a lost connection.
    s.cut_plain_get_after(3000);
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "progress", |j| j.done_bytes > 0);
    e.cancel_download(&id).unwrap();
    s.release();
    let j = wait_job(&rx, &mut seen, &id, "end", |j| {
        matches!(j.phase, JobPhase::Paused(_) | JobPhase::Failed(_))
    });
    assert_eq!(j.phase, JobPhase::Failed("Cancelled".into()));
    assert!(e.downloads().is_empty(), "{:?}", e.downloads());
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());

    // While paused: removed at once.
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    fs::create_dir_all(f.lib.join(format!(".importing-{id}"))).unwrap();
    e.cancel_download(&id).unwrap();
    assert!(e.downloads().is_empty());
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert!(e.charts().iter().all(|c| !c.path.starts_with(&f.lib)));
    assert!(matches!(e.cancel_download(&id), Err(EngineError::NotFound)));
}

#[test]
fn changed_on_server_restarts() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "Paused", |j| {
        j.phase == JobPhase::Paused(PauseWhy::NoInternet)
    });
    // A new edition of the bundle with one more chart.
    let a = kap_bytes(f.dir.path(), "a.kap", 70.0);
    let c = kap_bytes(f.dir.path(), "c.kap", 74.0);
    let newer = archives::seven_z(&[
        ("OSM-Baltic/a.kap", &a),
        ("OSM-Baltic/c.kap", &c),
        ("OSM-Baltic/d.kap", &kap_bytes(f.dir.path(), "d.kap", 76.0)),
    ]);
    let new_len = newer.len() as u64;
    s.replace_file("/baltic.7z", newer);
    e.resume_download(&id, false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Changed", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Changed));
    assert_eq!(j.done_bytes, 0);
    let part = f.lib.join(format!(".download-{id}/pack.part"));
    assert_eq!(fs::metadata(&part).unwrap().len(), 0);
    // Resume starts again from zero, with a new size check.
    e.resume_download(&id, false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(j.total_bytes, new_len);
    let folder = f.lib.join("OpenSeaMap Baltic");
    assert_eq!(charts_under(&e, &folder, ChartKind::Bsb), 3);
    assert_eq!(record(&folder)["length"], new_len);
}

#[test]
fn queue_and_import_slot() {
    let f = fx();
    let (b1, _) = kap_bundle(f.dir.path(), ArchiveKind::SevenZ);
    let (b2, _) = kap_bundle(f.dir.path(), ArchiveKind::Zip);
    let s = Server::start(vec![("/one.7z", b1), ("/two.zip", b2)]);
    let l = list(vec![
        source(
            "osm-kap",
            Format::Kap,
            ArchiveKind::SevenZ,
            &["*.kap", "info.txt"],
            vec![pack("one", "One", s.url("/one.7z"))],
        ),
        source(
            "zips",
            Format::Kap,
            ArchiveKind::Zip,
            &["*.kap"],
            vec![pack("two", "Two", s.url("/two.zip"))],
        ),
    ]);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.hold_plain_get_after(3000);
    let one = e.download_pack("osm-kap", "one", false).unwrap();
    wait_job(&rx, &mut seen, &one, "progress", |j| j.done_bytes > 0);
    // A folder import may open while a download runs.
    let plan = e
        .import_plan(
            &f.lib,
            "Mine",
            "content://tree/charts",
            vec![SourceEntry {
                rel_path: "m.kap".into(),
                size: 10,
                modified_ms: 1,
            }],
        )
        .unwrap();
    let two = e.download_pack("zips", "two", false).unwrap();
    assert_eq!(job(&e, &two).phase, JobPhase::Queued);
    s.release();
    wait_job(&rx, &mut seen, &one, "Committing", |j| {
        j.phase == JobPhase::Committing
    });
    // It waits while the import is open; the second job waits behind it.
    assert!(
        wait_job_for(&rx, &mut seen, &one, Duration::from_millis(1500), is_done).is_none(),
        "{seen:?}"
    );
    assert_eq!(job(&e, &one).phase, JobPhase::Committing);
    assert_eq!(job(&e, &two).phase, JobPhase::Queued);
    assert!(!f.lib.join("OpenSeaMap One").exists());
    e.import_abort(&plan.id);
    wait_job(&rx, &mut seen, &one, "Done", is_done);
    wait_job(&rx, &mut seen, &two, "Done", is_done);
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap One"), ChartKind::Bsb),
        2
    );
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap Two"), ChartKind::Bsb),
        2
    );
    // The import slot is free again.
    e.import_plan(&f.lib, "Mine", "content://tree/charts", vec![])
        .unwrap();
}

#[test]
fn damaged_archive_fails_and_deletes() {
    let f = fx();
    let data = archives::random_bytes(7, 4000);
    let mut bytes = archives::zip(&[("Top/a.kap", &data), ("Top/b.kap", b"bbbb")]);
    // Flip one byte inside a.kap's stored data: its CRC no longer matches.
    let at = bytes
        .windows(64)
        .position(|w| w == &data[1000..1064])
        .unwrap();
    bytes[at] ^= 0xff;
    let s = Server::start(vec![("/bad.zip", bytes)]);
    let l = list(vec![source(
        "osm-kap",
        Format::Kap,
        ArchiveKind::Zip,
        &["*.kap"],
        vec![pack("bad", "Bad", s.url("/bad.zip"))],
    )]);
    let e = f.open(&l);
    let rx = e.subscribe();
    let id = e.download_pack("osm-kap", "bad", false).unwrap();
    let j = wait_job(&rx, &mut Vec::new(), &id, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_) | JobPhase::Done)
    });
    match &j.phase {
        JobPhase::Failed(m) => assert!(m.contains("damaged") && m.contains("a.kap"), "{m}"),
        p => panic!("{p:?}"),
    }
    let dl = f.lib.join(format!(".download-{id}"));
    assert!(
        !dl.join("pack.part").exists(),
        "a damaged archive is deleted"
    );
    assert!(!f.lib.join(format!(".importing-{id}")).exists());
    assert!(!f.lib.join("OpenSeaMap Bad").exists());
    // The job stays in the list until it is discarded.
    assert!(matches!(job(&e, &id).phase, JobPhase::Failed(_)));
    e.cancel_download(&id).unwrap();
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
}

#[test]
fn no_room_during_unpack_keeps_archive() {
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    s.cut_plain_get_after(2000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut seen, &id, "Paused", |j| {
        matches!(j.phase, JobPhase::Paused(_))
    });
    // The disk fills up before the unpack.
    set_free(&f.lib, 1000);
    e.resume_download(&id, false).unwrap();
    let j = wait_job(&rx, &mut seen, &id, "NoRoom", |j| {
        matches!(
            j.phase,
            JobPhase::Paused(_) | JobPhase::Failed(_) | JobPhase::Done
        )
    });
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::NoRoom));
    assert_eq!(j.done_bytes, len);
    let part = f.lib.join(format!(".download-{id}/pack.part"));
    assert_eq!(
        fs::metadata(&part).unwrap().len(),
        len,
        "the archive is kept"
    );
    assert!(!f.lib.join(format!(".importing-{id}")).exists());
    // Room again: Resume only unpacks.
    set_free(&f.lib, 1 << 40);
    let served = s.bytes_served();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut seen, &id, "Done", is_done);
    assert_eq!(s.bytes_served(), served, "nothing downloaded again");
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap Baltic"), ChartKind::Bsb),
        2
    );
}

#[test]
fn second_download_of_same_folder_fails_for_now() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    let c = e.check_pack("osm-kap", "baltic-kap").unwrap();
    assert_eq!(c.replaces.as_deref(), Some("OpenSeaMap Baltic"));
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    let j = wait_job(&rx, &mut Vec::new(), &id, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_) | JobPhase::Done)
    });
    assert_eq!(j.phase, JobPhase::Failed("Already downloaded".into()));
    assert!(!f.lib.join(format!(".importing-{id}")).exists());
}

#[test]
fn no_library_folder_is_invalid_input() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let mut cfg = f.cfg();
    cfg.library_dirs.clear();
    let e = open(cfg);
    e.set_chart_sources_for_tests(Some(l));
    assert!(matches!(
        e.check_pack("osm-kap", "baltic-kap"),
        Err(EngineError::InvalidInput(_))
    ));
    assert!(matches!(
        e.download_pack("osm-kap", "baltic-kap", false),
        Err(EngineError::InvalidInput(_))
    ));
}

#[test]
fn refresh_saves_newer_list() {
    let f = fx();
    let mut newer = sources::bundled();
    newer.list_version += 10;
    let good = serde_json::to_string(&newer).unwrap();
    let s = Server::start(vec![
        ("/list.json", good.into_bytes()),
        ("/broken.json", b"{".to_vec()),
    ]);
    let e = open(f.cfg());
    assert_eq!(e.chart_sources(), sources::bundled());
    e.set_chart_sources_url_for_tests(&s.url("/broken.json"));
    assert!(matches!(
        e.refresh_chart_sources(),
        Err(EngineError::BadFile(_))
    ));
    assert_eq!(e.chart_sources(), sources::bundled());
    e.set_chart_sources_url_for_tests(&s.url("/list.json"));
    assert!(e.refresh_chart_sources().unwrap());
    assert_eq!(e.chart_sources().list_version, newer.list_version);
    assert!(
        !e.refresh_chart_sources().unwrap(),
        "not newer the second time"
    );
    drop(s);
    assert!(matches!(
        e.refresh_chart_sources(),
        Err(EngineError::NoInternet)
    ));
}

/// Two KAP packs, a 7z and a zip, on one server.
fn two_packs(f: &Fx) -> (Server, SourceList) {
    let (b1, _) = kap_bundle(f.dir.path(), ArchiveKind::SevenZ);
    let (b2, _) = kap_bundle(f.dir.path(), ArchiveKind::Zip);
    let s = Server::start(vec![("/one.7z", b1), ("/two.zip", b2)]);
    let l = list(vec![
        source(
            "osm-kap",
            Format::Kap,
            ArchiveKind::SevenZ,
            &["*.kap", "info.txt"],
            vec![pack("one", "One", s.url("/one.7z"))],
        ),
        source(
            "zips",
            Format::Kap,
            ArchiveKind::Zip,
            &["*.kap"],
            vec![pack("two", "Two", s.url("/two.zip"))],
        ),
    ]);
    (s, l)
}

/// Every job folder holds a readable `job.json` and no temp file.
fn assert_records_whole(f: &Fx) {
    for ent in fs::read_dir(&f.lib).unwrap().flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        if !name.starts_with(".download-") {
            continue;
        }
        let dir = ent.path();
        let v: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("job.json")).unwrap())
            .unwrap_or_else(|e| panic!("{name}/job.json: {e}"));
        assert!(v["phase"].is_object() || v["phase"].is_string(), "{v}");
        assert!(!dir.join("job.json.tmp").exists(), "{name}");
    }
}

#[test]
fn pause_resume_storm_keeps_records() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "progress", |j| j.done_bytes > 0);
    std::thread::scope(|sc| {
        for t in 0..4 {
            let (e, id) = (&e, &id);
            sc.spawn(move || {
                for i in 0..100 {
                    if (i + t) % 2 == 0 {
                        let _ = e.pause_download(id);
                    } else {
                        let _ = e.resume_download(id, false);
                    }
                }
            });
        }
        s.release();
    });
    let _ = e.pause_download(&id);
    drop(e);
    assert_records_whole(&f);
    let e = f.open(&l);
    for j in e.downloads() {
        assert!(
            !matches!(&j.phase, JobPhase::Failed(m) if m.contains("cannot be read")),
            "{j:?}"
        );
    }
    assert_records_whole(&f);
}

#[test]
fn stray_temp_record_is_ignored_and_removed() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let id = {
        let e = f.open(&l);
        let rx = e.subscribe();
        s.cut_plain_get_after(2000);
        let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
        wait_job(&rx, &mut Vec::new(), &id, "Paused", |j| {
            matches!(j.phase, JobPhase::Paused(_))
        });
        id
    };
    let dir = f.lib.join(format!(".download-{id}"));
    fs::write(dir.join("job.json.tmp"), b"{\"half\":").unwrap();
    let e = f.open(&l);
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
    assert_eq!(j.done_bytes, 2000);
    assert!(!dir.join("job.json.tmp").exists());
}

#[test]
fn panicking_job_fails_and_queue_moves_on() {
    let f = fx();
    let (_s, l) = two_packs(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    let mut seen = Vec::new();
    e.panic_next_download_for_tests();
    let one = e.download_pack("osm-kap", "one", false).unwrap();
    let two = e.download_pack("zips", "two", false).unwrap();
    let j = wait_job(&rx, &mut seen, &one, "Failed", |j| {
        matches!(j.phase, JobPhase::Failed(_) | JobPhase::Done)
    });
    assert_eq!(j.phase, JobPhase::Failed("Internal error".into()));
    wait_job(&rx, &mut seen, &two, "Done", is_done);
    // The failed one can run again.
    e.resume_download(&one, false).unwrap();
    wait_job(&rx, &mut seen, &one, "Done", is_done);
}

#[test]
fn second_download_of_a_listed_pack_is_busy() {
    let f = fx();
    let (s, l, _, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "progress", |j| j.done_bytes > 0);
    assert!(matches!(
        e.download_pack("osm-kap", "baltic-kap", false),
        Err(EngineError::Busy(_))
    ));
    s.release();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(e.downloads().len(), 1);
}

#[test]
fn drop_mid_transfer_then_resume() {
    let f = fx();
    let (s, l, len, _) = kap_fixture(&f);
    let e = f.open(&l);
    let rx = e.subscribe();
    s.hold_plain_get_after(3000);
    let id = e.download_pack("osm-kap", "baltic-kap", false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "progress", |j| j.done_bytes > 0);
    // The worker is stuck in a read: closing waits a moment, then lets it go.
    drop(e);
    s.release();
    // It stops at its next read, saves the job and lets the engine go:
    // then the event channel closes.
    loop {
        match rx.recv_timeout(WAIT) {
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(e) => panic!("the engine was never let go: {e}"),
        }
    }
    let e = f.open(&l);
    let j = job(&e, &id);
    assert_eq!(j.phase, JobPhase::Paused(PauseWhy::Restarted));
    assert!(j.done_bytes >= 3000 && j.done_bytes <= len, "{j:?}");
    let rx = e.subscribe();
    e.resume_download(&id, false).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    assert_eq!(
        charts_under(&e, &f.lib.join("OpenSeaMap Baltic"), ChartKind::Bsb),
        2
    );
}

/// Open with a hook that holds each job at the start of its final move:
/// it says "reached", then waits for "go".
fn open_held(f: &Fx, l: &SourceList) -> (Engine, Receiver<()>, std::sync::mpsc::Sender<()>) {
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

/// Download `pack`, hold it at the move, check that cancel and pause are
/// refused, let it go, and check the folder holds exactly `files`.
fn installing_is_refused(
    f: &Fx,
    l: &SourceList,
    source_id: &str,
    pack_id: &str,
    files: &[(&str, u64)],
) {
    let (e, reached, go) = open_held(f, l);
    let rx = e.subscribe();
    let id = e.download_pack(source_id, pack_id, false).unwrap();
    reached
        .recv_timeout(WAIT)
        .expect("the job never reached its move");
    assert_eq!(job(&e, &id).phase, JobPhase::Committing);
    for r in [e.cancel_download(&id), e.pause_download(&id)] {
        match r {
            Err(EngineError::Busy(m)) => assert_eq!(m, "Already installing"),
            other => panic!("{other:?}"),
        }
    }
    go.send(()).unwrap();
    wait_job(&rx, &mut Vec::new(), &id, "Done", is_done);
    let folder = f.lib.join("OpenSeaMap Baltic");
    for (rel, size) in files {
        let m = fs::metadata(folder.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(m.len(), *size, "{rel}");
    }
    let r = record(&folder);
    assert_eq!(r["source"], format!("download:{source_id}/{pack_id}"));
    assert!(f.work_dirs().is_empty(), "{:?}", f.work_dirs());
    assert_eq!(job(&e, &id).phase, JobPhase::Done);
}

#[test]
fn cancel_and_pause_refused_while_installing_7z() {
    let f = fx();
    let (_s, l, _, _) = kap_fixture(&f);
    let a = kap_bytes(f.dir.path(), "a.kap", 70.0).len() as u64;
    let b = kap_bytes(f.dir.path(), "b.kap", 72.0).len() as u64;
    installing_is_refused(
        &f,
        &l,
        "osm-kap",
        "baltic-kap",
        &[("a.kap", a), ("sub/b.kap", b), ("info.txt", 20_000)],
    );
    assert!(!f.lib.join("OpenSeaMap Baltic/readme.html").exists());
}

#[test]
fn cancel_and_pause_refused_while_installing_mbtiles() {
    let f = fx();
    let bytes = mbtiles_bytes(f.dir.path());
    let len = bytes.len() as u64;
    let s = Server::start(vec![("/baltic.mbtiles", bytes)]);
    let l = list(vec![source(
        "osm-mbtiles",
        Format::Mbtiles,
        ArchiveKind::None,
        &["*.mbtiles"],
        vec![pack("baltic-mbtiles", "Baltic", s.url("/baltic.mbtiles"))],
    )]);
    installing_is_refused(
        &f,
        &l,
        "osm-mbtiles",
        "baltic-mbtiles",
        &[("baltic-mbtiles.mbtiles", len)],
    );
}
