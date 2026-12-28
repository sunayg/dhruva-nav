// SPDX-License-Identifier: GPL-3.0-or-later

//! The list of let-in apps and their keys: anything unexpected lets nobody in.

use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use dhruva_ai_tools::gate::{Allow, AppKey, GateError, Grants, clean_name, code};

const LIST: &str = "connected_apps.json";

fn key(n: u8) -> AppKey {
    AppKey::from_bytes([n; 32])
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn write_private(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    set_mode(path, 0o600);
}

#[test]
fn missing_damaged_huge_or_open_list_lets_nobody_in() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let list = dir.path().join(LIST);
    assert!(grants.list().unwrap().is_empty());
    assert!(grants.find(&key(1)).is_none());

    let app = grants.add("A", &key(1).sha256(), Allow::default()).unwrap();
    assert!(grants.find(&key(1)).is_some());
    let good = fs::read_to_string(&list).unwrap();
    assert!(good.contains("\"v\":1"), "{good}");

    let entry = &good[good.find('[').unwrap() + 1..good.rfind(']').unwrap()];
    let same_hash = entry.replace(&app.id.to_string(), &uuid::Uuid::new_v4().to_string());
    let same_id = entry.replace(&key(1).sha256(), &key(2).sha256());
    let bad = [
        String::new(),
        "not json".to_string(),
        good[..good.len() / 2].to_string(),
        good.replace("\"v\":1", "\"v\":2"),
        good.replace("\"v\":1,", ""),
        good.replace("\"position\":false", "\"position\":\"yes\""),
        format!("{{\"v\":1,\"apps\":[{entry},{same_hash}]}}"),
        format!("{{\"v\":1,\"apps\":[{entry},{same_id}]}}"),
        good.clone() + &" ".repeat(256 * 1024),
    ];
    for text in &bad {
        write_private(&list, text);
        let start = &text[..text.len().min(200)];
        assert!(matches!(grants.list(), Err(GateError::Damaged)), "{start}");
        assert!(grants.find(&key(1)).is_none(), "{start}");
        assert!(
            matches!(
                grants.set_allow(app.id, Allow::default()),
                Err(GateError::Damaged)
            ),
            "{start}"
        );
        assert!(
            matches!(grants.remove(app.id), Err(GateError::Damaged)),
            "{start}"
        );
        assert_eq!(&fs::read_to_string(&list).unwrap(), text, "rewritten");
    }

    for open in [0o640, 0o604, 0o620, 0o602] {
        write_private(&list, &good);
        set_mode(&list, open);
        assert!(grants.list().is_err(), "{open:o}");
        assert!(grants.find(&key(1)).is_none(), "{open:o}");
    }

    // A link or a folder in its place is not the list either.
    fs::remove_file(&list).unwrap();
    write_private(&dir.path().join("other.json"), &good);
    std::os::unix::fs::symlink(dir.path().join("other.json"), &list).unwrap();
    assert!(grants.list().is_err());
    assert!(grants.find(&key(1)).is_none());
    fs::remove_file(&list).unwrap();
    fs::create_dir(&list).unwrap();
    assert!(grants.find(&key(1)).is_none());
}

#[test]
fn unknown_extra_fields_are_tolerated() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    grants.add("A", &key(1).sha256(), Allow::default()).unwrap();
    let list = dir.path().join(LIST);
    let text = fs::read_to_string(&list)
        .unwrap()
        .replace("\"v\":1", "\"v\":1,\"later\":true")
        .replace("\"name\":", "\"last_used\":null,\"name\":");
    write_private(&list, &text);
    assert!(grants.find(&key(1)).is_some());
}

#[test]
fn a_damaged_list_is_kept_when_the_next_app_is_added() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    write_private(&dir.path().join(LIST), "not json");
    grants.add("B", &key(2).sha256(), Allow::default()).unwrap();
    let kept = dir.path().join("connected_apps.json.damaged");
    assert_eq!(fs::read_to_string(kept).unwrap(), "not json");
    assert_eq!(grants.list().unwrap().len(), 1);

    // Grants in a list others could write are not carried over.
    set_mode(&dir.path().join(LIST), 0o666);
    grants.add("C", &key(3).sha256(), Allow::default()).unwrap();
    assert!(grants.find(&key(2)).is_none());
    assert!(grants.find(&key(3)).is_some());
}

#[test]
fn made_up_key_and_removed_key_find_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let app = grants.add("A", &key(1).sha256(), Allow::default()).unwrap();
    assert!(grants.find(&key(9)).is_none());
    grants.remove(app.id).unwrap();
    assert!(grants.find(&key(1)).is_none());
    assert!(grants.list().unwrap().is_empty());
    assert!(matches!(grants.remove(app.id), Err(GateError::NoSuchApp)));
    assert!(matches!(
        grants.set_allow(app.id, Allow::default()),
        Err(GateError::NoSuchApp)
    ));
}

#[test]
fn new_app_has_routes_and_position_off() {
    let allow = Allow::default();
    assert!(!allow.routes && !allow.position);

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("not-there-yet");
    let grants = Grants::at(&data);
    let app = grants.add("A", &key(1).sha256(), allow).unwrap();
    let found = grants.find(&key(1)).unwrap();
    assert_eq!(found, app);
    assert!(!found.allow.routes && !found.allow.position);
    assert_eq!(mode(&data.join(LIST)), 0o600);
    assert_eq!(mode(&data), 0o700);

    let routes = Allow {
        routes: true,
        position: false,
    };
    grants.set_allow(app.id, routes).unwrap();
    assert_eq!(grants.find(&key(1)).unwrap().allow, routes);
    assert_eq!(mode(&data.join(LIST)), 0o600);
}

#[test]
fn a_hash_is_listed_once_and_must_look_like_one() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let first = grants.add("A", &key(1).sha256(), Allow::default()).unwrap();
    let again = Allow {
        routes: true,
        position: true,
    };
    let second = grants.add("A2", &key(1).sha256(), again).unwrap();
    assert_eq!(second.id, first.id);
    assert_eq!(grants.list().unwrap(), vec![second]);
    for hash in ["", "abc", &"g".repeat(64), &"A".repeat(64)] {
        assert!(matches!(
            grants.add("B", hash, Allow::default()),
            Err(GateError::BadKeyHash)
        ));
    }
}

#[test]
fn a_full_list_is_not_written_past_its_limit() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let mut added = 0u32;
    let err = loop {
        let hash = format!("{added:064x}");
        match grants.add(&"n".repeat(40), &hash, Allow::default()) {
            Ok(_) => added += 1,
            Err(e) => break e,
        }
        assert!(added < 5000);
    };
    assert!(matches!(err, GateError::TooMany), "{err}");
    assert_eq!(grants.list().unwrap().len(), added as usize);
}

#[test]
fn two_windows_saving_at_once_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::thread::scope(|s| {
        for t in 0..4u32 {
            let folder = dir.path();
            s.spawn(move || {
                let grants = Grants::at(folder);
                for i in 0..10 {
                    let hash = format!("{:064x}", t * 100 + i);
                    grants.add("A", &hash, Allow::default()).unwrap();
                }
            });
        }
    });
    assert_eq!(Grants::at(dir.path()).list().unwrap().len(), 40);
}

#[test]
fn code_is_the_same_on_both_sides() {
    // 0x0000_002a = 42
    let hash = format!("0000002a{}", "0".repeat(56));
    assert_eq!(code(&hash), "0042");
    // 0xdeadbeef = 3735928559, big endian
    let hash = format!("deadbeef{}", "1".repeat(56));
    assert_eq!(code(&hash), "8559");
    assert_eq!(code(&key(7).sha256()), code(&key(7).sha256()));
    assert_eq!(
        key(0).sha256(),
        "66687aadf862bd776c8fc18b8e9f8e20089714856ee233b3902a591d0d5f2925"
    );
}

#[test]
fn key_is_never_in_debug_text_or_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let made = AppKey::load_or_make(dir.path(), "My AI app").unwrap();
    assert_eq!(format!("{made:?}"), "AppKey(..)");
    assert_eq!(format!("{:?}", key(171)), "AppKey(..)");

    let file = fs::read_dir(dir.path().join("keys"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&dir.path().join("keys")), 0o700);
    let bytes: [u8; 32] = fs::read(&file).unwrap().try_into().unwrap();
    assert_eq!(AppKey::from_bytes(bytes).sha256(), made.sha256());
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();

    let grants = Grants::at(dir.path());
    grants
        .add("My AI app", &made.sha256(), Allow::default())
        .unwrap();
    let list = fs::read(dir.path().join(LIST)).unwrap();
    assert!(!list.windows(32).any(|w| w == bytes));
    let list = String::from_utf8(list).unwrap();
    assert!(!list.contains(&hex));
    assert!(list.contains(&made.sha256()));
}

#[test]
fn two_running_apps_with_one_name_get_two_keys() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let first = AppKey::load_or_make(dir.path(), "AI").unwrap();
    let second = AppKey::load_or_make(dir.path(), "AI").unwrap();
    let other = AppKey::load_or_make(dir.path(), "Other").unwrap();
    assert_ne!(first.sha256(), second.sha256());
    assert_ne!(first.sha256(), other.sha256());

    let a = grants.add("AI", &first.sha256(), Allow::default()).unwrap();
    assert!(grants.find(&second).is_none(), "a separate request");
    grants
        .add("AI", &second.sha256(), Allow::default())
        .unwrap();
    grants.remove(a.id).unwrap();
    assert!(grants.find(&first).is_none());
    assert!(grants.find(&second).is_some());

    // The held key keeps its file; once let go, the next start takes it again.
    let (one, two) = (first.sha256(), second.sha256());
    drop(first);
    assert_eq!(
        AppKey::load_or_make(dir.path(), "AI").unwrap().sha256(),
        one
    );
    drop(second);
    let again = AppKey::load_or_make(dir.path(), "AI").unwrap();
    let next = AppKey::load_or_make(dir.path(), "AI").unwrap();
    assert_eq!((again.sha256(), next.sha256()), (one, two));
}

#[test]
fn a_broken_or_open_key_file_gives_a_new_key() {
    let dir = tempfile::tempdir().unwrap();
    let old = AppKey::load_or_make(dir.path(), "AI").unwrap().sha256();
    let file = fs::read_dir(dir.path().join("keys"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();

    set_mode(&file, 0o644);
    let new = AppKey::load_or_make(dir.path(), "AI").unwrap().sha256();
    assert_ne!(new, old, "others could have read it");
    assert_eq!(mode(&file), 0o600);

    write_private(&file, "half");
    let key = AppKey::load_or_make(dir.path(), "AI").unwrap();
    assert_eq!(fs::read(&file).unwrap().len(), 32);
    assert_ne!(key.sha256(), new);
}

#[test]
fn names_are_cleaned() {
    assert_eq!(clean_name("  My AI app  "), "My AI app");
    assert_eq!(
        clean_name("a\nb\u{7}c\u{202e}d\u{2066}e\u{200f}f\u{2028}g\u{200b}h"),
        "abcdefgh"
    );
    assert_eq!(clean_name(""), "Unnamed app");
    assert_eq!(clean_name(" \u{202e}\t "), "Unnamed app");
    assert_eq!(clean_name(&"å".repeat(100)), "å".repeat(40));
    assert_eq!(clean_name(&format!("{} b", "a".repeat(39))), "a".repeat(39));

    let dir = tempfile::tempdir().unwrap();
    let app = Grants::at(dir.path())
        .add("x\u{202e}y", &key(1).sha256(), Allow::default())
        .unwrap();
    assert_eq!(app.name, "xy");
}

/// The other half of `killed_while_saving_keeps_the_old_list`: run in its
/// own process, it saves until it is killed.
#[test]
fn saving_child() {
    let Some(folder) = std::env::var_os("DHRUVA_GATE_CHILD") else {
        return;
    };
    let grants = Grants::at(Path::new(&folder));
    for i in 0..100_000u32 {
        let app = grants
            .add("Child", &format!("{i:064x}"), Allow::default())
            .unwrap();
        if i % 2 == 0 {
            grants.remove(app.id).unwrap();
        }
        if grants.list().unwrap().len() > 30 {
            for app in grants.list().unwrap() {
                if app.name == "Child" {
                    grants.remove(app.id).unwrap();
                }
            }
        }
        println!("saved");
    }
}

#[test]
fn killed_while_saving_keeps_the_old_list() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let kept = grants
        .add("Kept", &key(1).sha256(), Allow::default())
        .unwrap();

    for saves in [1, 3, 7, 20, 41] {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["saving_child", "--exact", "--nocapture"])
            .env("DHRUVA_GATE_CHILD", dir.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let seen = out
            .lines()
            .map(Result::unwrap)
            .filter(|line| line.contains("saved"))
            .take(saves)
            .count();
        assert_eq!(seen, saves);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(grants.list().unwrap().contains(&kept), "after {saves}");
    }

    // A half written file left by a kill changes nothing and is replaced.
    write_private(&dir.path().join("connected_apps.json.tmp"), "{\"v\":1,");
    assert!(grants.list().unwrap().contains(&kept));
    grants
        .add("Next", &key(2).sha256(), Allow::default())
        .unwrap();
    assert!(grants.find(&key(2)).is_some());
    assert!(!dir.path().join("connected_apps.json.tmp").exists());
}
