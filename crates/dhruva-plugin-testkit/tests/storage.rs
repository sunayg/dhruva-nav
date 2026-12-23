// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The kit's data folder and picked files, with a guest that drives them
//! (`plugins/bad/storage-ops`; needs `scripts/build-plugins.sh`).

mod common;

use common::*;
use dhruva_plugin_testkit::{Kit, Permission, Value};

fn go(kit: &mut Kit, args: &[(&str, Value)]) -> String {
    match kit.command("go", args).expect("the command runs") {
        Value::Text(t) => t,
        other => panic!("not a text: {other:?}"),
    }
}

fn node_text(n: &dhruva_plugin_testkit::protocol::UiNode) -> Option<String> {
    match &n.kind {
        dhruva_plugin_testkit::protocol::UiKind::Text { text, .. } => Some(text.clone()),
        _ => None,
    }
}

fn t(s: &str) -> Value {
    Value::Text(s.into())
}

fn i(n: i64) -> Value {
    Value::Int(n)
}

/// FNV-1a, as the guest does it.
fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|k| (k * 7 % 253) as u8).collect()
}

fn started(quota_bytes: u64) -> Kit {
    plugin("storage-ops")
        .permissions(&[Permission::Files])
        .storage_bytes(quota_bytes)
        .start()
        .expect("storage-ops starts")
}

#[test]
fn files_are_written_read_listed_renamed_and_removed() {
    let mut kit = started(1 << 20);
    assert_eq!(
        go(
            &mut kit,
            &[
                ("op", t("write")),
                ("name", t("tides/a.txt")),
                ("data", t("hello"))
            ]
        ),
        "ok"
    );
    assert_eq!(
        go(&mut kit, &[("op", t("size")), ("name", t("tides/a.txt"))]),
        "size=5"
    );
    assert_eq!(
        go(&mut kit, &[("op", t("read")), ("name", t("tides/a.txt"))]),
        "5:hello"
    );
    assert_eq!(go(&mut kit, &[("op", t("list"))]), "tides/a.txt:5");
    assert_eq!(
        go(
            &mut kit,
            &[
                ("op", t("rename")),
                ("name", t("tides/a.txt")),
                ("to", t("b"))
            ]
        ),
        "ok"
    );
    assert_eq!(
        go(&mut kit, &[("op", t("size")), ("name", t("tides/a.txt"))]),
        "none"
    );
    assert_eq!(go(&mut kit, &[("op", t("list"))]), "b:5");
    assert_eq!(go(&mut kit, &[("op", t("remove")), ("name", t("b"))]), "ok");
    assert_eq!(go(&mut kit, &[("op", t("list"))]), "");
    // The folder on disk is the kit's own, and the empty folder is gone too.
    let dir = kit.data_path().expect("a folder").to_path_buf();
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);
}

#[test]
fn the_kit_refuses_the_names_the_engine_refuses() {
    let mut kit = started(1 << 20);
    let long = "a".repeat(256);
    let deep = ["d"; 9].join("/");
    let bad = [
        "",
        "../x",
        "a/../../b",
        "/abs",
        "a//b",
        "a\\b",
        "a\0b",
        ".hidden",
        "d/.hidden",
        ".",
        "..",
        "dl.part",
        "d/x.part",
        "sp ace",
        "tilde~",
        long.as_str(),
        deep.as_str(),
    ];
    for name in bad {
        for op in ["write", "read", "size", "remove"] {
            let r = go(
                &mut kit,
                &[("op", t(op)), ("name", t(name)), ("data", t("x"))],
            );
            assert!(
                r.starts_with("err HostError::InvalidInput"),
                "{op} {name:?} gave {r:?}"
            );
        }
        let r = go(
            &mut kit,
            &[("op", t("rename")), ("name", t("ok")), ("to", t(name))],
        );
        assert!(
            r.starts_with("err HostError::InvalidInput"),
            "rename to {name:?}: {r:?}"
        );
    }
    // Nothing was made in or beside the folder.
    let dir = kit.data_path().unwrap().to_path_buf();
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    assert!(!dir.parent().unwrap().join("x").exists());
    // The longest good name still works.
    let edge = ["abcdefghijklmnopqrstuvwxyz"; 8].join("/");
    assert!(edge.len() <= 255);
    assert_eq!(
        go(
            &mut kit,
            &[("op", t("write")), ("name", t(&edge)), ("data", t("y"))]
        ),
        "ok"
    );
}

#[test]
fn a_write_that_passes_the_quota_writes_nothing_and_says_no_room() {
    // 100,000 bytes, each file 4 KiB on top.
    let mut kit = started(100_000);
    let r = go(
        &mut kit,
        &[
            ("op", t("fill")),
            ("name", t("big")),
            ("cap", i(1_000_000)),
            ("chunk", i(4096)),
        ],
    );
    let landed: u64 = r
        .strip_prefix("bytes=")
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("{r}"));
    assert!(r.contains("err HostError::Unavailable(\"no room\")"), "{r}");
    assert!(
        landed + 4096 <= 100_000 && landed + 4096 + 4096 > 100_000,
        "{landed}"
    );
    // What is on disk is what the plugin saw land.
    let size = std::fs::metadata(kit.data_path().unwrap().join("big"))
        .unwrap()
        .len();
    assert_eq!(size, landed);
    // Files cost 4 KiB each: a few small ones run out too.
    let r = go(&mut kit, &[("op", t("fill-files")), ("cap", i(1000))]);
    assert!(r.contains("no room"), "{r}");
    // A refused write changed nothing; a cut gives room back.
    assert_eq!(
        go(&mut kit, &[("op", t("remove")), ("name", t("big"))]),
        "ok"
    );
    assert_eq!(
        go(
            &mut kit,
            &[("op", t("write")), ("name", t("again")), ("data", t("ok"))]
        ),
        "ok"
    );
}

#[test]
fn the_tenth_thousandth_entry_is_the_last_and_the_next_says_no_room() {
    // 10,000 files and folders together (the engine's cap), whatever the
    // quota: here 100 MiB, which 10,000 files of 4 KiB do not fill.
    let mut kit = started(100 << 20);
    let dir = kit.data_path().unwrap().to_path_buf();
    for n in 0..10_000 {
        std::fs::File::create(dir.join(format!("f{n}"))).unwrap();
    }
    let r = go(
        &mut kit,
        &[("op", t("write")), ("name", t("new")), ("data", t("x"))],
    );
    assert_eq!(r, "err HostError::Unavailable(\"no room\")");
    assert!(!dir.join("new").exists());
    // A file that is there takes more bytes.
    assert_eq!(
        go(
            &mut kit,
            &[("op", t("write")), ("name", t("f1")), ("data", t("x"))]
        ),
        "ok"
    );
    // A remove gives the place back.
    assert_eq!(
        go(&mut kit, &[("op", t("remove")), ("name", t("f2"))]),
        "ok"
    );
    assert_eq!(
        go(
            &mut kit,
            &[("op", t("write")), ("name", t("new")), ("data", t("x"))]
        ),
        "ok"
    );
}

#[test]
fn with_no_quota_there_is_no_storage() {
    let mut kit = plugin("storage-ops").start().unwrap();
    let r = go(
        &mut kit,
        &[("op", t("write")), ("name", t("a")), ("data", t("x"))],
    );
    assert_eq!(r, "err HostError::NotAllowed");
    assert!(kit.data_path().is_none());
}

#[test]
fn a_folder_the_author_gives_is_the_plugins_folder() {
    let dir = std::env::temp_dir().join(format!("dhruva-kit-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("seed.txt"), "seeded").unwrap();
    let mut kit = plugin("storage-ops")
        .data_dir(&dir)
        .start()
        .expect("starts");
    assert_eq!(kit.data_path(), Some(dir.as_path()));
    assert_eq!(
        go(&mut kit, &[("op", t("read")), ("name", t("seed.txt"))]),
        "6:seeded"
    );
    go(
        &mut kit,
        &[("op", t("write")), ("name", t("new/x")), ("data", t("n"))],
    );
    assert_eq!(std::fs::read_to_string(dir.join("new/x")).unwrap(), "n");
    drop(kit);
    // The author's folder is theirs: the kit leaves it.
    assert!(dir.join("seed.txt").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_part_of_a_big_read_is_at_most_one_mib_and_the_whole_arrives() {
    let mut kit = started(8 << 20);
    let data = bytes(2_500_000);
    std::fs::write(kit.data_path().unwrap().join("big.bin"), &data).unwrap();
    assert_eq!(
        go(&mut kit, &[("op", t("read-all")), ("name", t("big.bin"))]),
        format!("total={} sum={:016x}", data.len(), fnv(&data))
    );
    // A write bigger than a part never gets through the guest's own call.
    let r = go(
        &mut kit,
        &[
            ("op", t("read")),
            ("name", t("big.bin")),
            ("offset", i(2_000_000)),
            ("len", i(100)),
        ],
    );
    assert!(r.starts_with("100:"), "{r}");
}

#[test]
fn a_picked_file_is_read_in_parts_from_memory() {
    let data = bytes(2_500_000);
    let mut kit = plugin("storage-ops")
        .permissions(&[Permission::Files])
        .picked_file("forecast.grib", data.clone())
        .start()
        .unwrap();
    assert_eq!(
        go(&mut kit, &[("op", t("pick"))]),
        format!(
            "name=forecast.grib size={} total={} sum={:016x}",
            data.len(),
            data.len(),
            fnv(&data)
        )
    );
    assert_eq!(go(&mut kit, &[("op", t("picks"))]), "picks=1");
    // Reading again, and dropping, work.
    assert!(go(&mut kit, &[("op", t("pick-read"))]).contains("total=2500000"));
    assert_eq!(go(&mut kit, &[("op", t("pick-drop"))]), "ok");
    assert_eq!(go(&mut kit, &[("op", t("picks"))]), "picks=0");
    // The queue is used up: the picker is cancelled.
    assert_eq!(go(&mut kit, &[("op", t("pick"))]), "cancelled");
}

#[test]
fn at_most_four_picked_files_are_open() {
    let mut b = plugin("storage-ops").permissions(&[Permission::Files]);
    for k in 0..6 {
        b = b.picked_file(&format!("f{k}.bin"), bytes(10 + k));
    }
    let mut kit = b.start().unwrap();
    for k in 0..4 {
        let r = go(&mut kit, &[("op", t("pick"))]);
        assert!(r.starts_with(&format!("name=f{k}.bin")), "{r}");
    }
    let r = go(&mut kit, &[("op", t("pick"))]);
    assert!(r.starts_with("err HostError::Unavailable"), "{r}");
    // A dropped one frees a slot, and the fifth file is still the next.
    assert_eq!(go(&mut kit, &[("op", t("pick-drop"))]), "ok");
    let r = go(&mut kit, &[("op", t("pick"))]);
    assert!(r.starts_with("name=f4.bin"), "{r}");
}

#[test]
fn picking_needs_the_files_permission() {
    let mut kit = plugin("storage-ops")
        .picked_file("a.bin", bytes(5))
        .start()
        .unwrap();
    assert_eq!(
        go(&mut kit, &[("op", t("pick"))]),
        "err HostError::NotAllowed"
    );
}

#[test]
fn a_guest_using_storage_file_writes_and_reads_three_parts() {
    let kit = plugin("storage-probe")
        .storage_bytes(8 << 20)
        .start()
        .expect("storage-probe starts");
    let panel = kit.panel("main").expect("a panel");
    let status = panel
        .children
        .iter()
        .find(|c| c.id == "status")
        .expect("the status node");
    assert_eq!(
        node_text(status).as_deref(),
        Some("storage ok"),
        "{panel:?}"
    );
    let size = std::fs::metadata(kit.data_path().unwrap().join("probe/data.bin"))
        .unwrap()
        .len();
    assert_eq!(size, 2 * (1 << 20) + (512 << 10));
}

#[test]
fn the_same_guest_says_why_when_there_is_no_room() {
    let kit = plugin("storage-probe")
        .storage_bytes(1 << 20)
        .start()
        .expect("storage-probe starts");
    let panel = kit.panel("main").unwrap();
    let text = node_text(&panel.children[0]).unwrap();
    assert!(text.starts_with("storage failed: write"), "{text}");
    assert!(text.contains("no room"), "{text}");
}
