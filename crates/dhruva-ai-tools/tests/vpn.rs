// SPDX-License-Identifier: GPL-3.0-or-later

//! Keys and the switch for AI apps on other devices: in doubt, off.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use dhruva_ai_tools::vpn::{
    Found, SERVE_LOCK_FILE, STATUS_FILE, Status, Switch, VpnKey, VpnState, begin_replacing,
    finish_replacing, is_replacing, read_status, read_switch, save_switch,
};

const SWITCH: &str = "vpn.json";

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn write_private(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    set_mode(path, 0o600);
}

#[test]
fn key_is_typed_loosely_and_never_in_debug_text() {
    let key = VpnKey::make().unwrap();
    let shown = key.shown();
    let debug = format!("{key:?}");
    assert_eq!(debug, "VpnKey(..)");

    let bare = shown.replace('-', "");
    for typed in [
        shown.clone(),
        bare.clone(),
        bare.to_lowercase(),
        format!("  {} ", shown.replace('-', " ")),
    ] {
        let read = VpnKey::parse(&typed).unwrap();
        assert_eq!(read.sha256(), key.sha256(), "{typed}");
        assert_eq!(read.shown(), shown);
    }

    // What looks alike is read alike.
    let zeros_and_ones = VpnKey::parse(&"0111".repeat(7)).unwrap();
    for typed in ["oil1", "OIL1", "OiL1"] {
        let read = VpnKey::parse(&typed.repeat(7)).unwrap();
        assert_eq!(read.sha256(), zeros_and_ones.sha256(), "{typed}");
    }

    // SHA-256 of "dhruva-vpn-key:" and 28 zeros.
    let zeros = VpnKey::parse(&"0".repeat(28)).unwrap();
    assert_eq!(
        zeros.sha256(),
        "c32c8f9ca4e51ded62c4f1d29a8965948da9b883ab0d0fc725d8c85a4b58bab9"
    );
}

#[test]
fn ten_thousand_keys_differ_and_are_28_characters() {
    let mut seen = std::collections::HashSet::new();
    let mut letters = std::collections::HashSet::new();
    for _ in 0..10_000 {
        let shown = VpnKey::make().unwrap().shown();
        let groups: Vec<&str> = shown.split('-').collect();
        assert_eq!(groups.len(), 7, "{shown}");
        assert!(groups.iter().all(|g| g.len() == 4), "{shown}");
        letters.extend(groups.concat().chars());
        assert!(seen.insert(shown));
    }
    let mut letters: Vec<char> = letters.into_iter().collect();
    letters.sort_unstable();
    let crockford: Vec<char> = "0123456789ABCDEFGHJKMNPQRSTVWXYZ".chars().collect();
    assert_eq!(letters, crockford);
}

#[test]
fn wrong_length_and_other_characters_are_no_key() {
    let good = "7K3M".repeat(7);
    assert!(VpnKey::parse(&good).is_some());
    for bad in [
        String::new(),
        "-".repeat(28),
        good[1..].to_string(),
        format!("{good}0"),
        "7K3M".repeat(10_000),
        format!("{}u", &good[1..]),
        format!("{}_", &good[1..]),
        format!("{}=", &good[1..]),
        format!("{}é", &good[1..]),
        format!("{}\0", &good[1..]),
        format!("Bearer {good}"),
    ] {
        let start: String = bad.chars().take(40).collect();
        assert!(VpnKey::parse(&bad).is_none(), "{start:?}");
    }
}

#[test]
fn missing_damaged_or_open_switch_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("not-there-yet");
    let file = data.join(SWITCH);
    let off = Switch::default();
    assert!(!off.on && off.device.is_none());
    assert_eq!(read_switch(&data), off);

    let on = Switch {
        on: true,
        device: Some(Found {
            device: "wg0".into(),
            address: "10.8.0.2".parse().unwrap(),
        }),
    };
    save_switch(&data, &on).unwrap();
    assert_eq!(read_switch(&data), on);
    let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let good = fs::read_to_string(&file).unwrap();

    for text in [
        String::new(),
        "not json".into(),
        good[..good.len() - 1].to_string(),
        good.replace("\"v\":1", "\"v\":2"),
        good.replace("true", "\"yes\""),
        // A device remembered by name alone, and half of a pick.
        r#"{"v":1,"on":true,"device":"wg0"}"#.into(),
        r#"{"v":1,"on":true,"device":{"device":"wg0"}}"#.into(),
        good.clone() + &" ".repeat(4096),
    ] {
        write_private(&file, &text);
        let start = &text[..text.len().min(100)];
        assert_eq!(read_switch(&data), off, "{start}");
    }

    for open in [0o640, 0o604, 0o620, 0o602] {
        write_private(&file, &good);
        set_mode(&file, open);
        assert_eq!(read_switch(&data), off, "{open:o}");
    }

    // A link or a folder in its place is not the switch either.
    fs::remove_file(&file).unwrap();
    write_private(&data.join("other.json"), &good);
    std::os::unix::fs::symlink(data.join("other.json"), &file).unwrap();
    assert_eq!(read_switch(&data), off);
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_eq!(read_switch(&data), off);
    fs::remove_dir(&file).unwrap();

    // A damaged switch is put right by the next save.
    write_private(&file, "half");
    set_mode(&file, 0o666);
    save_switch(&data, &on).unwrap();
    assert_eq!(read_switch(&data), on);
    let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn status_without_a_running_server_is_none() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path();
    assert_eq!(read_status(own), None);

    let status = Status {
        v: 1,
        version: "1.0.0".into(),
        state: VpnState::Choose(vec![Found {
            device: "wg0".into(),
            address: "10.8.0.2".parse().unwrap(),
        }]),
        forwarded: true,
    };
    let text = serde_json::to_string(&status).unwrap();
    let file = own.join(STATUS_FILE);
    write_private(&file, &text);
    // Left behind by a server that is gone.
    assert_eq!(read_status(own), None);
    assert!(!own.join(SERVE_LOCK_FILE).exists(), "reading makes no file");

    let lock = fs::File::create(own.join(SERVE_LOCK_FILE)).unwrap();
    assert_eq!(read_status(own), None);
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::LockExclusive).unwrap();
    assert_eq!(read_status(own), Some(status.clone()));
    // Looking takes no lock from the server.
    assert_eq!(read_status(own), Some(status.clone()));

    // With a server, but nothing to trust.
    for bad in [
        text.replace("\"v\":1", "\"v\":2"),
        text[..text.len() / 2].to_string(),
        text.clone() + &" ".repeat(64 * 1024),
    ] {
        write_private(&file, &bad);
        assert_eq!(read_status(own), None);
    }
    write_private(&file, &text);
    set_mode(&file, 0o644);
    assert_eq!(read_status(own), None);
    fs::remove_file(&file).unwrap();
    assert_eq!(read_status(own), None);

    write_private(&file, &text);
    drop(lock);
    assert_eq!(read_status(own), None);
}

#[test]
fn turning_off_works_even_when_nothing_can_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let file = data.join(SWITCH);
    let on = Switch {
        on: true,
        device: None,
    };
    let off = Switch::default();
    save_switch(data, &on).unwrap();

    // A folder where the new file goes: nothing can be written.
    let temp = data.join("vpn.json.tmp");
    fs::create_dir(&temp).unwrap();
    fs::write(temp.join("x"), "x").unwrap();
    assert!(save_switch(data, &on).is_err());
    assert_eq!(read_switch(data), on);
    save_switch(data, &off).unwrap();
    assert!(!file.exists());
    assert_eq!(read_switch(data), off);
    // Already gone is off too.
    save_switch(data, &off).unwrap();

    // Nor can it be taken away: that must be told.
    fs::create_dir(&file).unwrap();
    assert!(save_switch(data, &off).is_err());
}

#[test]
fn a_replacement_turns_the_switch_on_again_only_if_no_one_else_wrote_it() {
    let dir = tempfile::TempDir::new().unwrap();
    let data = dir.path().join("data");
    let on = Switch {
        on: true,
        device: Some(Found {
            device: "wg0".into(),
            address: "10.8.0.2".parse().unwrap(),
        }),
    };
    save_switch(&data, &on).unwrap();
    assert!(begin_replacing(&data).unwrap());
    assert!(!read_switch(&data).on && is_replacing(&data));
    assert!(!begin_replacing(&data).unwrap(), "it is off already");
    assert!(finish_replacing(&data).unwrap());
    assert_eq!(read_switch(&data), on);
    assert!(!is_replacing(&data));

    // A person turns it off meanwhile, whether or not a VPN was picked.
    for before in [
        on.clone(),
        Switch {
            on: true,
            device: None,
        },
    ] {
        save_switch(&data, &before).unwrap();
        assert!(begin_replacing(&data).unwrap());
        save_switch(&data, &Switch::default()).unwrap();
        assert!(!is_replacing(&data));
        assert!(!finish_replacing(&data).unwrap());
        assert_eq!(read_switch(&data), Switch::default());
    }
}
