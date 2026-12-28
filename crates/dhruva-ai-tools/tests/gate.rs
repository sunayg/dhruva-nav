// SPDX-License-Identifier: GPL-3.0-or-later

//! The list of let-in apps and their keys: anything unexpected lets nobody in.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Barrier;
use std::time::{Duration, Instant};

use dhruva_ai_tools::gate::{Allow, AppKey, GateError, Grants, PluginGrant, Via, clean_name, code};
use dhruva_ai_tools::vpn::VpnKey;
use uuid::Uuid;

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
                grants.set_allow(app.id, Allow::default(), Allow::default()),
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
        grants.set_allow(app.id, Allow::default(), Allow::default()),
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
    grants.set_allow(app.id, allow, routes).unwrap();
    assert_eq!(grants.find(&key(1)).unwrap().allow, routes);
    assert_eq!(mode(&data.join(LIST)), 0o600);
}

#[test]
fn a_window_that_shows_old_choices_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (Grants::at(dir.path()), Grants::at(dir.path()));
    let off = Allow::default();
    let app = first.add("A", &key(1).sha256(), off).unwrap();
    let position = Allow {
        routes: false,
        position: true,
    };
    let routes = Allow {
        routes: true,
        position: false,
    };
    // Both show "off". The first window turns position on.
    first.set_allow(app.id, off, position).unwrap();
    let err = second.set_allow(app.id, off, routes).unwrap_err();
    assert!(matches!(err, GateError::Changed), "{err}");
    assert_eq!(
        err.to_string(),
        "These choices changed in another window. Look again, then change them."
    );
    assert_eq!(second.find(&key(1)).unwrap().allow, position);
    // Having looked again, it can.
    second.set_allow(app.id, position, routes).unwrap();
    assert_eq!(first.find(&key(1)).unwrap().allow, routes);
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

    let file = key_file(dir.path());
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

/// The one key file in `folder`.
fn key_file(folder: &Path) -> PathBuf {
    let mut keys: Vec<PathBuf> = fs::read_dir(folder.join("keys"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "key"))
        .collect();
    assert_eq!(keys.len(), 1, "{keys:?}");
    keys.remove(0)
}

/// Sixteen servers start at once; they must all end with the key on disk.
fn start_together(folder: &Path) -> String {
    let barrier = Barrier::new(16);
    let hashes: Vec<String> = std::thread::scope(|s| {
        let started: Vec<_> = (0..16)
            .map(|_| {
                s.spawn(|| {
                    barrier.wait();
                    AppKey::load_or_make(folder, "AI").unwrap().sha256()
                })
            })
            .collect();
        started.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let bytes: [u8; 32] = fs::read(key_file(folder)).unwrap().try_into().unwrap();
    let on_disk = AppKey::from_bytes(bytes).sha256();
    for hash in &hashes {
        assert_eq!(hash, &on_disk);
    }
    // No half made files are left beside it.
    assert_eq!(fs::read_dir(folder.join("keys")).unwrap().count(), 2);
    on_disk
}

#[test]
fn one_name_is_one_key_also_when_started_together() {
    for _ in 0..20 {
        let dir = tempfile::tempdir().unwrap();
        start_together(dir.path());
    }
}

#[test]
fn a_damaged_key_is_replaced_once_when_started_together() {
    for _ in 0..20 {
        let dir = tempfile::tempdir().unwrap();
        AppKey::load_or_make(dir.path(), "AI").unwrap();
        write_private(&key_file(dir.path()), "half");
        start_together(dir.path());
    }
}

#[test]
fn names_that_show_the_same_share_a_key() {
    let dir = tempfile::tempdir().unwrap();
    let load = |name: &str| AppKey::load_or_make(dir.path(), name).unwrap();
    // Both held at once, as by two running servers.
    let (first, second) = (load("AI"), load("AI"));
    assert_eq!(first.sha256(), second.sha256());
    assert_eq!(load("AI ").sha256(), first.sha256());
    assert_eq!(load(" A\u{202e}I").sha256(), first.sha256());
}

#[test]
fn another_name_is_another_key() {
    let dir = tempfile::tempdir().unwrap();
    let load = |name: &str| AppKey::load_or_make(dir.path(), name).unwrap();
    assert_ne!(load("Other").sha256(), load("AI").sha256());
}

/// Hold a lock as another program might, and see the wait give up.
fn held<T>(lock: &Path, work: impl FnOnce() -> T) -> T {
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)
        .unwrap();
    rustix::fs::flock(&file, rustix::fs::FlockOperation::LockExclusive).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        // Lets go after 6 s, so that a wait with no end fails, not hangs.
        s.spawn(move || {
            let _ = rx.recv_timeout(Duration::from_secs(6));
            drop(file);
        });
        let start = Instant::now();
        let got = work();
        let took = start.elapsed();
        tx.send(()).unwrap();
        assert!(took >= Duration::from_millis(1900), "{took:?}");
        assert!(took < Duration::from_secs(4), "{took:?}");
        got
    })
}

#[test]
fn a_lock_held_by_someone_else_is_given_up_on() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let app = grants.add("A", &key(1).sha256(), Allow::default()).unwrap();
    let lock = dir.path().join("connected_apps.lock");
    assert!(
        held(&lock, || grants.add(
            "B",
            &key(2).sha256(),
            Allow::default()
        ))
        .is_err()
    );
    assert!(held(&lock, || grants.remove(app.id)).is_err());
    assert_eq!(grants.list().unwrap(), vec![app]);

    fs::create_dir(dir.path().join("keys")).unwrap();
    let lock = dir.path().join("keys/.lock");
    assert!(held(&lock, || AppKey::load_or_make(dir.path(), "AI")).is_err());
}

#[test]
fn a_saved_change_is_not_reported_as_failed() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let grants = Grants::at(&data);
    grants.add("A", &key(1).sha256(), Allow::default()).unwrap();
    // The folder can be written but not opened to sync it. (Root can.)
    set_mode(&data, 0o300);
    let added = grants.add("B", &key(2).sha256(), Allow::default());
    set_mode(&data, 0o700);
    added.unwrap();
    assert!(grants.find(&key(2)).is_some());
}

#[test]
fn a_broken_or_open_key_file_gives_a_new_key() {
    let dir = tempfile::tempdir().unwrap();
    let old = AppKey::load_or_make(dir.path(), "AI").unwrap().sha256();
    let file = key_file(dir.path());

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
    for blank in [
        '\u{3164}',
        '\u{115f}',
        '\u{1160}',
        '\u{ffa0}',
        '\u{ad}',
        '\u{2800}',
        '\u{34f}',
        '\u{17b4}',
        '\u{180b}',
        '\u{fe0f}',
        '\u{1d173}',
        '\u{e0100}',
    ] {
        let name = format!(" {blank} {blank}");
        assert_eq!(clean_name(&name), "Unnamed app", "{blank:?}");
    }
    assert_eq!(clean_name("so\u{ad}ft"), "soft");
    assert_eq!(clean_name("\u{2764}\u{fe0f}"), "\u{2764}\u{fe0f}");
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
    for _ in 0..100_000 {
        let app = grants
            .add("Child", &key(3).sha256(), Allow::default())
            .unwrap();
        grants.remove(app.id).unwrap();
    }
}

#[test]
fn killed_while_saving_keeps_the_old_list() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let temp = dir.path().join("connected_apps.json.tmp");
    // A long list, so that each save takes a while.
    for i in 0..300u32 {
        let hash = format!("{i:064x}");
        grants.add("Kept", &hash, Allow::default()).unwrap();
    }
    let kept = grants.list().unwrap();

    let mut mid_save = 0;
    for _ in 0..200 {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["saving_child", "--exact"])
            .env("DHRUVA_GATE_CHILD", dir.path())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        // The temporary file is there only while a save is under way.
        let start = Instant::now();
        while !temp.exists() {
            assert!(start.elapsed() < Duration::from_secs(10), "no save seen");
        }
        child.kill().unwrap();
        child.wait().unwrap();

        let now = grants.list().unwrap();
        assert!(now.len() == 300 || now.len() == 301, "{}", now.len());
        assert_eq!(now[..300], kept[..]);
        // Still there: the kill came before the save was done.
        if temp.exists() {
            mid_save += 1;
            fs::remove_file(&temp).unwrap();
        }
        if mid_save == 5 {
            break;
        }
    }
    assert_eq!(mid_save, 5, "kills that landed inside a save");

    // A half written file left by a kill changes nothing and is replaced.
    write_private(&temp, "{\"v\":1,");
    assert_eq!(grants.list().unwrap()[..300], kept[..]);
    grants
        .add("Next", &key(2).sha256(), Allow::default())
        .unwrap();
    assert!(grants.find(&key(2)).is_some());
    assert!(!temp.exists());
}

#[test]
fn a_name_keeps_at_most_two_marks_in_a_row() {
    let stacked = format!("A{}b{}", "\u{301}".repeat(20), "\u{489}".repeat(3));
    assert_eq!(clean_name(&stacked), "A\u{301}\u{301}b\u{489}\u{489}");
    // A hidden character between them doesn't start a new run.
    assert_eq!(
        clean_name("A\u{301}\u{301}\u{200b}\u{301}"),
        "A\u{301}\u{301}"
    );
    // Marks in ordinary writing stay.
    let hindi = "\u{939}\u{93f}\u{902}\u{926}\u{940}";
    assert_eq!(clean_name(hindi), hindi);
}

#[test]
fn a_vpn_key_is_not_found_as_a_computer_key_nor_the_other_way() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let phone = VpnKey::make().unwrap();
    let here = grants.add("A", &key(1).sha256(), Allow::default()).unwrap();
    let there = grants
        .add_vpn("Phone", &phone.sha256(), Allow::default())
        .unwrap();
    assert_eq!((here.via, there.via), (Via::Computer, Via::Vpn));

    assert_eq!(grants.find(&key(1)), Some(here));
    assert_eq!(grants.find_vpn(&phone.sha256()), Some(there.clone()));
    assert_eq!(grants.find_vpn(&key(1).sha256()), None);
    assert_eq!(grants.find_vpn(""), None);
    // The same hash, listed for the other way in.
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    grants
        .add_vpn("A", &key(1).sha256(), Allow::default())
        .unwrap();
    assert_eq!(grants.find(&key(1)), None);
    // Never moved to the other way in, either way round.
    let before = grants.list().unwrap();
    assert!(matches!(
        grants.add("B", &key(1).sha256(), Allow::default()),
        Err(GateError::OtherWayIn)
    ));
    assert_eq!(grants.list().unwrap(), before);
    let here = grants.add("C", &key(2).sha256(), Allow::default()).unwrap();
    assert!(matches!(
        grants.add_vpn("D", &key(2).sha256(), Allow::default()),
        Err(GateError::OtherWayIn)
    ));
    assert_eq!(grants.find(&key(2)), Some(here));
    assert!(matches!(
        grants.add_vpn("B", "abc", Allow::default()),
        Err(GateError::BadKeyHash)
    ));

    // A way in this Dhruva doesn't know lets nobody in.
    let list = dir.path().join(LIST);
    let text = fs::read_to_string(&list).unwrap();
    assert!(text.contains("\"via\":\"vpn\""), "{text}");
    write_private(&list, &text.replace("\"vpn\"", "\"radio\""));
    assert!(matches!(grants.list(), Err(GateError::Damaged)));
}

#[test]
fn a_list_from_part_1_reads_as_computer_apps() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let hash = key(1).sha256();
    write_private(
        &dir.path().join(LIST),
        &format!(
            "{{\"v\":1,\"apps\":[{{\"id\":\"{}\",\"name\":\"A\",\"key_sha256\":\"{hash}\",\
             \"allow\":{{\"routes\":true,\"position\":false}},\"added\":\"2026-12-01T10:00:00Z\"}}]}}",
            uuid::Uuid::new_v4()
        ),
    );
    let app = grants.find(&key(1)).unwrap();
    assert_eq!(app.via, Via::Computer);
    assert!(app.allow.routes);
    assert_eq!(grants.find_vpn(&hash), None);
}

fn plugin(id: &str, key: Option<&str>) -> PluginGrant {
    PluginGrant {
        id: id.to_string(),
        key: key.map(str::to_string),
        network: false,
    }
}

/// The plugins switched on for the app `id`.
fn plugins_of(grants: &Grants, id: Uuid) -> Vec<PluginGrant> {
    let apps = grants.list().unwrap();
    apps.into_iter().find(|a| a.id == id).unwrap().plugins
}

const BOTH: Allow = Allow {
    routes: true,
    position: true,
};

#[test]
fn a_new_app_and_an_older_list_have_no_plugins() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let app = grants.add("A", &key(1).sha256(), BOTH).unwrap();
    assert!(app.plugins.is_empty());
    assert!(!app.may_use("org.a", None, false, false));

    // A list written before there were switches.
    let list = dir.path().join(LIST);
    let text = fs::read_to_string(&list).unwrap();
    let older = text.replace(",\"plugins\":[]", "");
    assert_ne!(older, text);
    write_private(&list, &older);
    assert!(plugins_of(&grants, app.id).is_empty());
}

#[test]
fn a_switch_is_kept_and_taken_away() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let a = grants.add("A", &key(1).sha256(), BOTH).unwrap().id;
    let b = grants.add("B", &key(2).sha256(), BOTH).unwrap().id;
    let (one, two) = (plugin("org.one", None), plugin("org.two", Some("k")));
    grants.set_plugin(a, &[], one.clone(), true).unwrap();
    grants
        .set_plugin(a, std::slice::from_ref(&one), two.clone(), true)
        .unwrap();
    grants.set_plugin(b, &[], one.clone(), true).unwrap();
    assert_eq!(plugins_of(&grants, a), [one.clone(), two.clone()]);

    let shown = plugins_of(&grants, a);
    grants.set_plugin(a, &shown, one.clone(), false).unwrap();
    assert_eq!(plugins_of(&grants, a), std::slice::from_ref(&two));

    // Removed from Dhruva: gone from every app.
    grants.forget_plugin("org.one").unwrap();
    assert!(plugins_of(&grants, b).is_empty());
    assert_eq!(plugins_of(&grants, a), [two]);
    assert!(matches!(
        grants.set_plugin(Uuid::new_v4(), &[], one, true),
        Err(GateError::NoSuchApp)
    ));
}

#[test]
fn another_key_or_no_key_is_not_the_same_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let id = grants.add("A", &key(1).sha256(), BOTH).unwrap().id;
    grants
        .set_plugin(id, &[], plugin("org.a", Some("theirs")), true)
        .unwrap();
    let app = grants.list().unwrap().remove(0);
    assert!(app.may_use("org.a", Some("theirs"), false, false));
    assert!(!app.may_use("org.a", Some("another"), false, false));
    assert!(!app.may_use("org.a", None, false, false));
    assert!(!app.may_use("org.b", Some("theirs"), false, false));

    // Switching the new one on replaces the old one.
    let shown = app.plugins;
    grants
        .set_plugin(id, &shown, plugin("org.a", None), true)
        .unwrap();
    let app = grants.list().unwrap().remove(0);
    assert_eq!(app.plugins.len(), 1);
    assert!(app.may_use("org.a", None, false, false));
    assert!(!app.may_use("org.a", Some("theirs"), false, false));
}

#[test]
fn position_off_closes_a_plugin_that_needs_it() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let id = grants.add("A", &key(1).sha256(), BOTH).unwrap().id;
    grants
        .set_plugin(id, &[], plugin("org.a", None), true)
        .unwrap();
    let app = grants.list().unwrap().remove(0);
    assert!(app.may_use("org.a", None, true, true));

    let routes = Allow {
        routes: true,
        position: false,
    };
    grants.set_allow(id, BOTH, routes).unwrap();
    let app = grants.list().unwrap().remove(0);
    assert_eq!(app.plugins, [plugin("org.a", None)], "the switch stays");
    assert!(!app.may_use("org.a", None, true, false));
    assert!(app.may_use("org.a", None, false, true));

    grants.set_allow(id, routes, Allow::default()).unwrap();
    let app = grants.list().unwrap().remove(0);
    assert!(!app.may_use("org.a", None, false, true));
    assert!(app.may_use("org.a", None, false, false));
}

#[test]
fn a_change_from_another_window_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let id = grants.add("A", &key(1).sha256(), BOTH).unwrap().id;
    let one = plugin("org.one", None);
    grants.set_plugin(id, &[], one.clone(), true).unwrap();
    let err = grants.set_plugin(id, &[], plugin("org.two", None), true);
    assert!(matches!(err, Err(GateError::Changed)), "{err:?}");
    assert_eq!(plugins_of(&grants, id), [one]);
}

#[test]
fn at_most_64_plugins() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let id = grants.add("A", &key(1).sha256(), BOTH).unwrap().id;
    let mut shown = Vec::new();
    for n in 0..64 {
        let p = plugin(&format!("org.p{n}"), None);
        grants.set_plugin(id, &shown, p.clone(), true).unwrap();
        shown.push(p);
    }
    let err = grants.set_plugin(id, &shown, plugin("org.more", None), true);
    assert!(matches!(err, Err(GateError::TooManyPlugins)), "{err:?}");
    assert_eq!(plugins_of(&grants, id), shown);
    // One already on can still be switched on again, and off.
    let first = shown[0].clone();
    grants.set_plugin(id, &shown, first.clone(), true).unwrap();
    let shown = plugins_of(&grants, id);
    grants.set_plugin(id, &shown, first, false).unwrap();
}

#[test]
fn letting_a_listed_key_in_again_clears_its_plugins() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let id = grants.add("A", &key(1).sha256(), BOTH).unwrap().id;
    grants
        .set_plugin(id, &[], plugin("org.a", None), true)
        .unwrap();
    let again = grants.add("A", &key(1).sha256(), BOTH).unwrap();
    assert_eq!(again.id, id);
    assert!(plugins_of(&grants, id).is_empty());
}

#[test]
fn a_plugin_with_the_network_keeps_it_through_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let grants = Grants::at(dir.path());
    let id = grants.add("A", &key(1).sha256(), BOTH).unwrap().id;
    let online = PluginGrant {
        network: true,
        ..plugin("org.a", None)
    };
    grants.set_plugin(id, &[], online.clone(), true).unwrap();
    // Another change writes the list again.
    grants.set_allow(id, BOTH, Allow::default()).unwrap();
    assert_eq!(plugins_of(&grants, id), [online]);
}
