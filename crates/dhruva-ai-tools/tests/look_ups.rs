// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::thread;

use chrono::{DateTime, TimeZone, Utc};
use dhruva_ai_tools::look_ups::{LookUp, add_look_up, add_look_up_if, look_ups, remove_look_ups};
use uuid::Uuid;

fn at(s: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(1_800_000_000 + s, 0).unwrap()
}

fn look(s: i64) -> LookUp {
    LookUp {
        at: at(s),
        tool: format!("tool_{s}"),
        allowed: s % 2 == 0,
    }
}

fn file(dir: &Path, app: Uuid) -> std::path::PathBuf {
    dir.join("look-ups").join(format!("{app}.json"))
}

#[test]
fn newest_first_and_at_most_50() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    assert!(look_ups(dir.path(), app).is_empty());
    for s in 0..60 {
        add_look_up(dir.path(), app, look(s)).unwrap();
    }
    let got = look_ups(dir.path(), app);
    assert_eq!(got.len(), 50);
    assert_eq!(got[0], look(59));
    assert_eq!(got[49], look(10));
    let mode = fs::metadata(file(dir.path(), app)).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
    // Each app has its own list.
    assert!(look_ups(dir.path(), Uuid::new_v4()).is_empty());
}

#[test]
fn a_damaged_file_is_an_empty_list_and_is_begun_again() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    add_look_up(dir.path(), app, look(1)).unwrap();
    for bad in [&b"not json"[..], &[b'['; 200_000]] {
        fs::write(file(dir.path(), app), bad).unwrap();
        assert!(look_ups(dir.path(), app).is_empty());
    }
    add_look_up(dir.path(), app, look(2)).unwrap();
    assert_eq!(look_ups(dir.path(), app), vec![look(2)]);
}

#[test]
fn writers_at_once_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    thread::scope(|s| {
        for t in 0..4 {
            let dir = dir.path();
            s.spawn(move || {
                for i in 0..10 {
                    add_look_up(dir, app, look(t * 10 + i)).unwrap();
                }
            });
        }
    });
    assert_eq!(look_ups(dir.path(), app).len(), 40);
    let left: Vec<_> = fs::read_dir(dir.path().join("look-ups"))
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "tmp")
        })
        .collect();
    assert!(left.is_empty());
}

#[test]
fn removing_an_app_deletes_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    remove_look_ups(dir.path(), app).unwrap();
    add_look_up(dir.path(), app, look(1)).unwrap();
    remove_look_ups(dir.path(), app).unwrap();
    assert!(!file(dir.path(), app).exists());
}

#[test]
fn removing_waits_for_the_writers_lock() {
    let dir = tempfile::TempDir::new().unwrap();
    let app = uuid::Uuid::new_v4();
    let look_up = LookUp {
        at: chrono::Utc::now(),
        tool: "tides".into(),
        allowed: true,
    };
    add_look_up(dir.path(), app, look_up).unwrap();
    // As a server that is writing this file holds it.
    let lock = std::fs::File::open(dir.path().join("look-ups/.lock")).unwrap();
    lock.lock().unwrap();
    let own = dir.path().to_path_buf();
    let removing = std::thread::spawn(move || remove_look_ups(&own, app));
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(look_ups(dir.path(), app).len(), 1);
    lock.unlock().unwrap();
    removing.join().unwrap().unwrap();
    assert!(look_ups(dir.path(), app).is_empty());
}

#[test]
fn an_app_removed_meanwhile_gets_no_file_again() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    add_look_up_if(dir.path(), app, look(1), || false).unwrap();
    assert!(look_ups(dir.path(), app).is_empty());
    assert!(!dir.path().join(format!("look-ups/{app}.json")).exists());
    add_look_up_if(dir.path(), app, look(2), || true).unwrap();
    assert_eq!(look_ups(dir.path(), app).len(), 1);
}
