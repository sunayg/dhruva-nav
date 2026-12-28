// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading Dhruva's data file without touching it.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use dhruva_ai_tools::saved::Saved;
use dhruva_core::LatLon;
use dhruva_engine::{Engine, EngineConfig, Route, Waypoint};
use rusqlite::Connection;

const OPEN_ONCE: &str = "Open Dhruva once, then ask again.";

fn open_dhruva(dir: &Path) -> Engine {
    let e = Engine::open(EngineConfig::new(dir.to_path_buf(), Vec::new())).unwrap();
    assert!(e.wait_for_data_open(Duration::from_secs(20)));
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(20)));
    e
}

fn route(name: &str) -> Route {
    let point = |lat, lon| Waypoint {
        id: uuid::Uuid::new_v4(),
        name: "p".into(),
        pos: LatLon { lat, lon },
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    Route {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        points: vec![point(50.0, -1.0), point(50.1, -1.0)],
    }
}

/// A data folder as Dhruva leaves it, with one route.
///
/// The database files are copies: an engine's threads can still write in its
/// folder for a moment after it is dropped.
fn dhruva_folder() -> tempfile::TempDir {
    let used = tempfile::tempdir().unwrap();
    open_dhruva(used.path()).save_route(&route("Home")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for name in ["dhruva.sqlite", "dhruva-safety.sqlite"] {
        let copy = dir.path().join(name);
        Connection::open(used.path().join(name))
            .unwrap()
            .execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
            .unwrap();
        // The copy is not in WAL mode; Dhruva's files are.
        Connection::open(&copy)
            .unwrap()
            .pragma_update(None, "journal_mode", "WAL")
            .unwrap();
    }
    dir
}

fn route_names(saved: &Saved) -> Vec<String> {
    saved
        .read(|s| Ok(s.list_routes()?.into_iter().map(|r| r.name).collect()))
        .unwrap()
}

/// Every file under `dir` except SQLite's `-wal` and `-shm`, with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.to_string_lossy().into_owned();
        if path.is_dir() {
            out.extend(files(&path));
        } else if !name.ends_with("-wal") && !name.ends_with("-shm") {
            let bytes = std::fs::read(&path).unwrap();
            out.insert(path, bytes);
        }
    }
    out
}

fn put_setting(conn: &Connection, key: &str, value: &str) {
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
        [key, value],
    )
    .unwrap();
}

#[test]
fn reads_routes_while_dhruva_writes() {
    let dir = tempfile::tempdir().unwrap();
    let dhruva = open_dhruva(dir.path());
    dhruva.save_route(&route("First")).unwrap();
    let saved = Saved::at(dir.path());
    assert!(saved.exists());
    assert_eq!(route_names(&saved), ["First"]);

    let (holding_tx, holding_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        let saved = &saved;
        let reader = scope.spawn(move || {
            saved.read(|s| {
                let before = s.list_routes()?.len();
                holding_tx.send(()).unwrap();
                done_rx.recv().unwrap();
                Ok((before, s.list_routes()?.len()))
            })
        });
        holding_rx.recv().unwrap();
        let start = Instant::now();
        dhruva.save_route(&route("Second")).unwrap();
        let took = start.elapsed();
        done_tx.send(()).unwrap();
        // One read sees one state of the file.
        assert_eq!(reader.join().unwrap().unwrap(), (1, 1));
        assert!(took < Duration::from_millis(250), "write took {took:?}");
    });
    assert_eq!(route_names(&saved), ["First", "Second"]);
}

#[test]
fn changes_no_file_in_dhruvas_folder() {
    let dir = dhruva_folder();
    let saved = Saved::at(dir.path());

    let before = files(dir.path());
    assert_eq!(route_names(&saved), ["Home"]);
    saved.reader_settings().unwrap();
    assert!(files(dir.path()) == before, "a file changed");

    // With changes still in the WAL, reading must not move them over.
    let writer = Connection::open(dir.path().join("dhruva.sqlite")).unwrap();
    put_setting(&writer, "chart_detail", "2");
    let before = files(dir.path());
    let rows = saved.reader_settings().unwrap().rows;
    assert!(rows.contains(&("chart_detail".into(), "2".into())));
    assert!(files(dir.path()) == before, "a file changed");

    // Also when Dhruva was killed and left them there, so that the reader
    // is the only one with the file open.
    let killed = tempfile::tempdir().unwrap();
    for name in ["dhruva.sqlite", "dhruva.sqlite-wal"] {
        std::fs::copy(dir.path().join(name), killed.path().join(name)).unwrap();
    }
    let before = files(killed.path());
    let rows = Saved::at(killed.path()).reader_settings().unwrap().rows;
    assert!(rows.contains(&("chart_detail".into(), "2".into())));
    assert!(files(killed.path()) == before, "a file changed");
}

#[test]
fn a_missing_file_is_not_created() {
    let dir = tempfile::tempdir().unwrap();
    let saved = Saved::at(dir.path());
    assert!(!saved.exists());
    assert!(saved.reader_settings().is_err());
    assert!(files(dir.path()).is_empty());
}

#[test]
fn never_opens_the_safety_file() {
    use rustix::fs::inotify;
    use std::os::unix::fs::PermissionsExt;
    let dir = dhruva_folder();
    let safety = dir.path().join("dhruva-safety.sqlite");
    assert!(safety.exists());
    // Root ignores the mode, so also watch for any open of the file.
    let watch = inotify::init(inotify::CreateFlags::NONBLOCK).unwrap();
    inotify::add_watch(&watch, &safety, inotify::WatchFlags::OPEN).unwrap();
    std::fs::set_permissions(&safety, std::fs::Permissions::from_mode(0o000)).unwrap();

    let saved = Saved::at(dir.path());
    assert_eq!(route_names(&saved), ["Home"]);
    saved.reader_settings().unwrap();

    let mut buf = [std::mem::MaybeUninit::uninit(); 512];
    let event = inotify::Reader::new(&watch, &mut buf).next().map(|_| ());
    assert_eq!(
        event,
        Err(rustix::io::Errno::AGAIN),
        "the safety file was opened"
    );
}

#[test]
fn another_schema_version_is_refused() {
    for version in [99, 1] {
        let dir = dhruva_folder();
        let db = dir.path().join("dhruva.sqlite");
        let conn = Connection::open(&db).unwrap();
        conn.pragma_update(None, "user_version", version).unwrap();
        drop(conn);
        let before = files(dir.path());

        let saved = Saved::at(dir.path());
        let err = saved.read(|s| s.list_routes()).unwrap_err();
        assert_eq!(err.to_string(), OPEN_ONCE, "version {version}");
        let err = saved.reader_settings().unwrap_err();
        assert_eq!(err.to_string(), OPEN_ONCE, "version {version}");
        assert!(files(dir.path()) == before, "a file changed");
    }
}

#[test]
fn anchor_and_follow_settings_are_not_copied() {
    let dir = dhruva_folder();
    let conn = Connection::open(dir.path().join("dhruva.sqlite")).unwrap();
    conn.execute("DELETE FROM settings", []).unwrap();
    let mut wanted: Vec<String> = [
        "chart_dirs",
        "library_dirs_known",
        "chart_group_active",
        "chart_groups_auto",
        "chart_detail",
        "hidden_charts",
        "charts_off",
        "chart_folder_names",
        "chart_folder_order",
        "s52",
        "tide_files",
        "tides_builtin_off",
        "cm93_offsets/a",
        "cm93_offsets/b",
    ]
    .map(String::from)
    .to_vec();
    let others = [
        "anchor",
        "boat_gps",
        "mob",
        "mob_unreadable",
        "follow",
        "follow_suspended",
        "safety_store_id",
        "recording_track",
        "variation",
        "cm93_offsets",
        "CM93_OFFSETS/c",
    ];
    for key in wanted.iter().map(String::as_str).chain(others) {
        put_setting(&conn, key, "1");
    }

    let saved = Saved::at(dir.path());
    let first = saved.reader_settings().unwrap();
    let mut keys: Vec<String> = first.rows.iter().map(|(k, _)| k.clone()).collect();
    keys.sort();
    wanted.sort();
    assert_eq!(keys, wanted);
    assert!(first.groups.is_empty());

    // The fingerprint follows what is copied, and nothing else.
    put_setting(&conn, "anchor", "2");
    assert_eq!(saved.reader_settings().unwrap(), first);
    put_setting(&conn, "s52", "2");
    let second = saved.reader_settings().unwrap();
    assert_ne!(second.fingerprint, first.fingerprint);
    conn.execute(
        "INSERT INTO chart_groups (id, name, sort, elements)
         VALUES ('g', 'Coast', 0, '[{\"path\":\"/c\",\"excluded\":[]}]')",
        [],
    )
    .unwrap();
    let third = saved.reader_settings().unwrap();
    assert_eq!(third.groups.len(), 1);
    assert_eq!(third.groups[0].name, "Coast");
    assert_ne!(third.fingerprint, second.fingerprint);
}

/// The data folder for `child_holds_a_read`.
const CHILD_DIR: &str = "DHRUVA_TEST_HOLD_READ";

/// Not a test of its own: the child process of the test below. It holds a
/// read until it is killed (or its parent goes away).
#[test]
fn child_holds_a_read() {
    let Some(dir) = std::env::var_os(CHILD_DIR) else {
        return;
    };
    Saved::at(Path::new(&dir))
        .read(|s| {
            s.list_routes()?;
            println!("HOLDING");
            std::io::stdout().flush().unwrap();
            std::io::stdin().read_line(&mut String::new()).unwrap();
            Ok(())
        })
        .unwrap();
}

#[test]
fn killed_halfway_leaves_the_file_whole() {
    let dir = dhruva_folder();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_holds_a_read", "--nocapture"])
        .env(CHILD_DIR, dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(
        lines.any(|l| l.unwrap().contains("HOLDING")),
        "the child ended without reading"
    );
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());

    let conn = Connection::open(dir.path().join("dhruva.sqlite")).unwrap();
    let check: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    drop(conn);
    open_dhruva(dir.path()).save_route(&route("After")).unwrap();
    assert_eq!(route_names(&Saved::at(dir.path())), ["Home", "After"]);
}
