// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine serves a plugin's data folder by name (spec §10.3): names,
//! links, quota and a full disk.

use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Arc;

use dhruva_engine::plugins::files::{Download, Reservation};
use dhruva_engine::plugins::services::{QuotaCell, scan_folder};
use dhruva_engine::plugins::storage::{Folder, MAX_FILE_PART_BYTES, check_name};
use dhruva_plugin_protocol::HostError;

const ENTRY: u64 = 4096;
const LIMIT: u64 = 10 << 20;

fn open(dir: &Path, limit: u64) -> (Folder, Arc<QuotaCell>) {
    let cell = Arc::new(QuotaCell::default());
    let f = Folder::open(dir, cell.clone(), limit).unwrap();
    (f, cell)
}

/// What the quota should say: the scan (bytes and 4 KiB per file).
fn on_disk(dir: &Path) -> u64 {
    scan_folder(dir, 100_000, 16).bytes
}

/// A download of `size` bytes into `name`, whole.
fn download(
    dir: &Path,
    cell: &Arc<QuotaCell>,
    limit: u64,
    name: &str,
    size: usize,
) -> Result<u64, HostError> {
    let res = Reservation::new(cell.clone(), limit)?;
    let mut dl = Download::create(dir, name, res)?;
    for c in vec![7u8; size].chunks(8192) {
        dl.write(c)?;
    }
    dl.commit()
}

#[test]
fn part_constant_is_one_mib() {
    assert_eq!(MAX_FILE_PART_BYTES, 1_048_576);
}

#[test]
fn round_trip_in_parts() {
    let d = tempfile::tempdir().unwrap();
    let (f, _) = open(d.path(), 10 << 20);
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    for (i, c) in data.chunks(100_000).enumerate() {
        f.write("a/b/c.bin", (i * 100_000) as u64, c).unwrap();
    }
    assert_eq!(f.size("a/b/c.bin"), Some(300_000));
    let mut got = Vec::new();
    let mut off = 0u64;
    loop {
        let p = f.read("a/b/c.bin", off, 70_000).unwrap();
        if p.is_empty() {
            break;
        }
        off += p.len() as u64;
        got.extend_from_slice(&p);
    }
    assert_eq!(got, data);
    // Overwrite in the middle.
    f.write("a/b/c.bin", 10, b"HELLO").unwrap();
    assert_eq!(f.read("a/b/c.bin", 8, 9).unwrap(), {
        let mut v = data[8..17].to_vec();
        v[2..7].copy_from_slice(b"HELLO");
        v
    });
    assert_eq!(f.size("nope"), None);
}

#[test]
fn read_short_and_past_end() {
    let d = tempfile::tempdir().unwrap();
    let (f, _) = open(d.path(), 1 << 20);
    f.write("x", 0, b"12345").unwrap();
    assert_eq!(f.read("x", 3, 100).unwrap(), b"45");
    assert_eq!(f.read("x", 5, 10).unwrap(), b"");
    assert_eq!(f.read("x", 500, 10).unwrap(), b"");
    assert!(matches!(
        f.read("x", 0, MAX_FILE_PART_BYTES as u32 + 1),
        Err(HostError::TooLarge)
    ));
    assert!(f.read("missing", 0, 10).is_err());
}

#[test]
fn write_past_end_refused() {
    let d = tempfile::tempdir().unwrap();
    let (f, cell) = open(d.path(), 1 << 20);
    assert!(f.write("x", 1, b"a").is_err());
    assert_eq!(f.size("x"), None);
    f.write("x", 0, b"abc").unwrap();
    assert!(f.write("x", 4, b"z").is_err());
    f.write("x", 3, b"d").unwrap();
    assert_eq!(f.read("x", 0, 10).unwrap(), b"abcd");
    assert_eq!(cell.stored(), on_disk(d.path()));
    // A part over the cap is refused.
    let big = vec![0u8; MAX_FILE_PART_BYTES + 1];
    assert!(matches!(f.write("y", 0, &big), Err(HostError::TooLarge)));
}

#[test]
fn bad_names_refused() {
    let long = "a".repeat(256);
    let ok255 = "a".repeat(255);
    let nine = "a/b/c/d/e/f/g/h/i";
    let eight = "a/b/c/d/e/f/g/h";
    for bad in [
        "",
        "..",
        ".",
        "a/../b",
        "/a",
        "a//b",
        "a/",
        "a\\b",
        "a\0b",
        ".hidden",
        "a/.hidden",
        "x.part",
        "a/x.part",
        "sp ace",
        "é",
        long.as_str(),
        nine,
    ] {
        assert!(check_name(bad).is_err(), "{bad:?} should be refused");
    }
    for good in [
        "a",
        "a.b-c_d",
        "a/b/c.txt",
        ok255.as_str(),
        eight,
        "x.partial",
    ] {
        // The 255-byte name is one part: fine.
        assert!(check_name(good).is_ok(), "{good:?} should pass");
    }
    let d = tempfile::tempdir().unwrap();
    let (f, _) = open(d.path(), 1 << 20);
    for bad in ["..", "/a", "a//b", "a\\b", "a\0b", ".hidden", "x.part"] {
        assert!(matches!(
            f.write(bad, 0, b"x"),
            Err(HostError::InvalidInput(_))
        ));
        assert!(matches!(f.read(bad, 0, 1), Err(HostError::InvalidInput(_))));
        assert_eq!(f.size(bad), None);
        assert!(matches!(f.remove(bad), Err(HostError::InvalidInput(_))));
        assert!(matches!(
            f.set_size(bad, 0),
            Err(HostError::InvalidInput(_))
        ));
    }
    assert!(f.rename("a", "..").is_err());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
}

#[test]
fn links_in_the_folder_are_refused() {
    let out = tempfile::tempdir().unwrap();
    std::fs::write(out.path().join("secret"), b"top secret").unwrap();
    std::fs::create_dir(out.path().join("dir")).unwrap();
    std::fs::write(out.path().join("dir/inner"), b"inner").unwrap();
    let d = tempfile::tempdir().unwrap();
    symlink(out.path().join("secret"), d.path().join("flink")).unwrap();
    symlink(out.path().join("dir"), d.path().join("dlink")).unwrap();
    symlink(out.path().join("nothing"), d.path().join("dangling")).unwrap();
    let (f, _) = open(d.path(), 1 << 20);
    assert!(f.read("flink", 0, 100).is_err());
    assert!(f.write("flink", 0, b"x").is_err());
    assert!(f.write("dangling", 0, b"x").is_err());
    assert!(f.read("dlink/inner", 0, 100).is_err());
    assert!(f.write("dlink/new", 0, b"x").is_err());
    assert!(f.set_size("flink", 0).is_err());
    assert!(f.remove("dlink/inner").is_err());
    assert_eq!(f.size("flink"), None);
    assert_eq!(f.size("dlink/inner"), None);
    // Nothing outside moved.
    assert_eq!(
        std::fs::read(out.path().join("secret")).unwrap(),
        b"top secret"
    );
    assert!(!out.path().join("dir/new").exists());
    assert!(!out.path().join("nothing").exists());
    assert!(out.path().join("dir/inner").exists());
    // A rename onto a link, or from one, is refused too.
    f.write("real", 0, b"r").unwrap();
    assert!(f.rename("real", "flink").is_err());
    assert!(f.rename("flink", "other").is_err());
    assert_eq!(
        std::fs::read(out.path().join("secret")).unwrap(),
        b"top secret"
    );
    // The listing does not follow them.
    let l = f.list();
    assert_eq!(l, vec![("real".to_string(), 1)]);
}

#[test]
fn a_fifo_is_refused_without_blocking() {
    let d = tempfile::tempdir().unwrap();
    rustix::fs::mknodat(
        rustix::fs::CWD,
        d.path().join("pipe"),
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::from_raw_mode(0o600),
        0,
    )
    .unwrap();
    let (f, _) = open(d.path(), 1 << 20);
    assert!(f.read("pipe", 0, 10).is_err());
    assert!(f.write("pipe", 0, b"x").is_err());
    assert!(f.set_size("pipe", 0).is_err());
    assert_eq!(f.size("pipe"), None);
    assert!(f.list().is_empty());
}

#[test]
fn quota_refuses_before_writing() {
    let d = tempfile::tempdir().unwrap();
    // Room for one file of 1000 bytes (and its 4 KiB), not for two.
    let (f, cell) = open(d.path(), ENTRY + 1000);
    f.write("a", 0, &[1u8; 1000]).unwrap();
    assert_eq!(cell.stored(), ENTRY + 1000);
    assert!(matches!(f.write("a", 1000, b"x"), Err(HostError::TooLarge)));
    assert_eq!(f.size("a"), Some(1000));
    assert!(matches!(f.write("b", 0, b"x"), Err(HostError::TooLarge)));
    assert_eq!(f.size("b"), None);
    assert!(!d.path().join("b").exists());
    // set_size beyond the quota refused, file unchanged.
    assert!(matches!(f.set_size("a", 1001), Err(HostError::TooLarge)));
    assert_eq!(f.size("a"), Some(1000));
    // Overwriting in place needs no more room.
    f.write("a", 0, &[2u8; 1000]).unwrap();
    // Shrinking gives room back.
    f.set_size("a", 10).unwrap();
    f.write("a", 10, &[3u8; 990]).unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
    // A refused write that would have made a folder leaves none behind.
    assert!(f.write("deep/er/file", 0, b"x").is_err());
    assert!(!d.path().join("deep").exists());
}

#[test]
fn quota_equals_scan_after_a_run() {
    let d = tempfile::tempdir().unwrap();
    let (f, cell) = open(d.path(), 10 << 20);
    f.write("a", 0, &[1u8; 5000]).unwrap();
    f.write("dir/b", 0, &[2u8; 123]).unwrap();
    f.write("dir/sub/c", 0, &[3u8; 70_000]).unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
    f.set_size("a", 100).unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
    f.set_size("dir/b", 4000).unwrap();
    assert_eq!(f.size("dir/b"), Some(4000));
    assert_eq!(
        f.read("dir/b", 120, 10).unwrap(),
        [2, 2, 2, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(cell.stored(), on_disk(d.path()));
    f.rename("a", "dir/sub/a2").unwrap();
    assert_eq!(f.size("a"), None);
    assert_eq!(cell.stored(), on_disk(d.path()));
    // Rename onto an existing file replaces it.
    f.rename("dir/b", "dir/sub/c").unwrap();
    assert_eq!(f.size("dir/sub/c"), Some(4000));
    assert_eq!(cell.stored(), on_disk(d.path()));
    f.remove("dir/sub/a2").unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
    f.remove("dir/sub/c").unwrap();
    // Empty folders above the file went too.
    assert!(!d.path().join("dir").exists());
    assert_eq!(cell.stored(), 0);
    assert_eq!(cell.stored(), on_disk(d.path()));
    // Removing what is not there is an error and changes nothing.
    assert!(f.remove("a").is_err());
    // A new Folder on the same folder starts from what is on disk.
    f.write("k", 0, b"kk").unwrap();
    let (_g, cell2) = open(d.path(), 10 << 20);
    assert_eq!(cell2.stored(), ENTRY + 2);
}

#[test]
fn remove_keeps_folders_that_still_hold_something() {
    let d = tempfile::tempdir().unwrap();
    let (f, _) = open(d.path(), 1 << 20);
    f.write("d/x", 0, b"1").unwrap();
    f.write("d/e/y", 0, b"2").unwrap();
    f.remove("d/e/y").unwrap();
    assert!(!d.path().join("d/e").exists());
    assert!(d.path().join("d/x").exists());
}

#[test]
fn list_is_sorted_and_flat() {
    let d = tempfile::tempdir().unwrap();
    let (f, _) = open(d.path(), 1 << 20);
    f.write("b", 0, b"12").unwrap();
    f.write("a/z", 0, b"1").unwrap();
    f.write("a/y", 0, b"123").unwrap();
    f.write("c", 0, b"").unwrap();
    assert_eq!(
        f.list(),
        vec![
            ("a/y".to_string(), 3),
            ("a/z".to_string(), 1),
            ("b".to_string(), 2),
            ("c".to_string(), 0)
        ]
    );
}

#[test]
fn quota_zero_refuses_everything() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("old"), b"data").unwrap();
    let (f, _) = open(d.path(), 0);
    assert!(f.read("old", 0, 4).is_err());
    assert!(f.write("new", 0, b"x").is_err());
    assert!(f.set_size("old", 0).is_err());
    assert!(f.remove("old").is_err());
    assert!(f.rename("old", "o2").is_err());
    assert_eq!(f.size("old"), None);
    assert!(f.list().is_empty());
    assert!(!d.path().join("new").exists());
    assert!(d.path().join("old").exists());
}

#[test]
fn disk_full_says_no_room_and_keeps_the_count() {
    let d = tempfile::tempdir().unwrap();
    let (f, cell) = open(d.path(), 10 << 20);
    f.write("a", 0, b"hello").unwrap();
    f.fail_next_write_full();
    let e = f.write("b/new", 0, &[1u8; 9000]).unwrap_err();
    assert!(
        matches!(&e, HostError::Unavailable(m) if m.contains("no room")),
        "{e:?}"
    );
    assert_eq!(cell.stored(), on_disk(d.path()));
    // Only the next write failed.
    f.write("a", 5, b" world").unwrap();
    assert_eq!(f.read("a", 0, 20).unwrap(), b"hello world");
    assert_eq!(cell.stored(), on_disk(d.path()));
    // A failed write leaves no empty folder behind.
    assert!(!d.path().join("b").exists());
}

#[test]
fn a_landed_download_is_in_the_count() {
    let d = tempfile::tempdir().unwrap();
    let (f, cell) = open(d.path(), LIMIT);
    f.write("s", 0, &[1u8; 700]).unwrap();
    assert_eq!(
        download(d.path(), &cell, LIMIT, "d.bin", 30_000).unwrap(),
        30_000
    );
    assert_eq!(cell.reserved(), 0);
    assert_eq!(cell.stored(), on_disk(d.path()));
    assert_eq!(cell.stored(), 700 + 30_000 + 2 * ENTRY);
    // A download over a file of the same name replaces it in the count.
    assert_eq!(
        download(d.path(), &cell, LIMIT, "d.bin", 1000).unwrap(),
        1000
    );
    assert_eq!(cell.stored(), on_disk(d.path()));
    // The storage service sees, replaces, renames and removes it.
    assert_eq!(f.size("d.bin"), Some(1000));
    f.write("d.bin", 0, b"zz").unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
    f.rename("d.bin", "sub/e.bin").unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
    f.remove("sub/e.bin").unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
    assert_eq!(cell.stored(), 700 + ENTRY);
    // A download that fails leaves nothing held and nothing counted.
    let before = cell.stored();
    let res = Reservation::new(cell.clone(), LIMIT).unwrap();
    let mut dl = Download::create(d.path(), "gone", res).unwrap();
    dl.write(&[0u8; 5000]).unwrap();
    assert!(cell.reserved() > 0);
    drop(dl);
    assert_eq!(cell.reserved(), 0);
    assert_eq!(cell.stored(), before);
    assert!(!d.path().join("gone.part").exists());
}

#[test]
fn a_download_replacing_a_link_counts_right() {
    let out = tempfile::tempdir().unwrap();
    std::fs::write(out.path().join("big"), vec![0u8; 50_000]).unwrap();
    let d = tempfile::tempdir().unwrap();
    symlink(out.path().join("big"), d.path().join("d.bin")).unwrap();
    let (_f, cell) = open(d.path(), LIMIT);
    download(d.path(), &cell, LIMIT, "d.bin", 100).unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
    assert_eq!(std::fs::read(out.path().join("big")).unwrap().len(), 50_000);
}

#[test]
fn a_part_file_at_open_is_not_counted_twice() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("real"), [0u8; 100]).unwrap();
    std::fs::write(d.path().join("busy.part"), [0u8; 9000]).unwrap();
    let (_f, cell) = open(d.path(), LIMIT);
    assert_eq!(cell.stored(), 100 + ENTRY);
}

#[test]
fn writes_and_downloads_share_one_limit() {
    let d = tempfile::tempdir().unwrap();
    // Room for two files and 10,000 bytes in all.
    let limit = 2 * ENTRY + 10_000;
    let (f, cell) = open(d.path(), limit);
    let res = Reservation::new(cell.clone(), limit).unwrap();
    let mut dl = Download::create(d.path(), "d.bin", res).unwrap();
    dl.write(&[0u8; 6000]).unwrap();
    // The storage write sees the download's hold: 6000 + 5000 > 10,000.
    assert!(matches!(
        f.write("s", 0, &[0u8; 5000]),
        Err(HostError::TooLarge)
    ));
    f.write("s", 0, &[0u8; 4000]).unwrap();
    // The download sees the storage write: no more room.
    assert!(matches!(dl.write(&[0u8; 1]), Err(HostError::TooLarge)));
    assert_eq!(dl.commit().unwrap(), 6000);
    assert_eq!(cell.stored(), on_disk(d.path()));
    assert!(cell.stored() <= limit);
    // Now everything is stored: nothing more fits, either way.
    assert!(f.write("s", 4000, b"x").is_err());
    assert!(Reservation::new(cell.clone(), limit).is_err());
    // A second download after the first landed counts the first.
    let (f2, cell2) = open(d.path(), limit);
    assert_eq!(cell2.stored(), cell.stored());
    drop(f2);
}

#[test]
fn a_write_in_flight_holds_its_room_against_a_download() {
    // Many threads write and download against one small limit: the count
    // never passes it, and it ends equal to the disk.
    let d = tempfile::tempdir().unwrap();
    let limit = 8 * ENTRY + 200_000;
    let (f, cell) = open(d.path(), limit);
    let f = Arc::new(f);
    std::thread::scope(|s| {
        for t in 0..4 {
            let f = f.clone();
            let cell = cell.clone();
            let dir = d.path().to_path_buf();
            s.spawn(move || {
                for i in 0..20 {
                    if t % 2 == 0 {
                        let _ = f.write(&format!("w{t}-{i}"), 0, &[1u8; 15_000]);
                    } else {
                        let _ = download(&dir, &cell, limit, &format!("d{t}-{i}"), 15_000);
                    }
                    let (st, held) = cell.used();
                    assert!(st + held <= limit);
                }
            });
        }
    });
    assert_eq!(cell.reserved(), 0);
    assert_eq!(cell.stored(), on_disk(d.path()));
    assert!(cell.stored() <= limit);
}

#[test]
fn a_hard_link_is_not_written_through() {
    let out = tempfile::tempdir().unwrap();
    std::fs::write(out.path().join("outside"), b"outside data").unwrap();
    let d = tempfile::tempdir().unwrap();
    std::fs::hard_link(out.path().join("outside"), d.path().join("hl")).unwrap();
    let (f, cell) = open(d.path(), LIMIT);
    assert!(f.write("hl", 0, b"X").is_err());
    assert!(f.set_size("hl", 0).is_err());
    assert!(f.rename("hl", "other").is_err());
    assert!(f.rename("hl", "hl").is_err());
    assert_eq!(
        std::fs::read(out.path().join("outside")).unwrap(),
        b"outside data"
    );
    assert!(d.path().join("hl").exists());
    assert_eq!(cell.stored(), on_disk(d.path()));
    // Two names in the folder for one file: refused too, count unchanged.
    f.write("one", 0, b"1").unwrap();
    std::fs::hard_link(d.path().join("one"), d.path().join("two")).unwrap();
    let before = cell.stored();
    assert!(f.rename("one", "two").is_err());
    assert!(f.write("two", 0, b"2").is_err());
    assert_eq!(cell.stored(), before);
}

#[test]
fn disk_full_part_way_through_a_file_with_data() {
    let d = tempfile::tempdir().unwrap();
    let (f, cell) = open(d.path(), LIMIT);
    f.write("a", 0, &[1u8; 1000]).unwrap();
    f.fail_next_write_full_after(300);
    let e = f.write("a", 1000, &[2u8; 5000]).unwrap_err();
    assert!(
        matches!(&e, HostError::Unavailable(m) if m.contains("no room")),
        "{e:?}"
    );
    // 300 bytes went down before it failed; the count follows the disk.
    assert_eq!(f.size("a"), Some(1300));
    assert_eq!(cell.stored(), on_disk(d.path()));
    assert_eq!(cell.reserved(), 0);
    // An overwrite inside the file that fails part way: size unchanged.
    f.fail_next_write_full_after(10);
    assert!(f.write("a", 0, &[3u8; 100]).is_err());
    assert_eq!(f.size("a"), Some(1300));
    assert_eq!(cell.stored(), on_disk(d.path()));
    assert_eq!(cell.reserved(), 0);
    // A new file part written then failed: the partial file stays, counted.
    f.fail_next_write_full_after(50);
    assert!(f.write("n/b", 0, &[4u8; 500]).is_err());
    assert_eq!(f.size("n/b"), Some(50));
    assert_eq!(cell.stored(), on_disk(d.path()));
}

/// A download of `size` bytes lands as the hook fires (in the middle of
/// another measuring of the folder).
fn land_in_the_gap(dir: &Path, cell: &Arc<QuotaCell>, limit: u64, name: &str, size: usize) {
    let (dir, c, name) = (dir.to_path_buf(), cell.clone(), name.to_string());
    cell.set_mid_scan_hook(Arc::new(move || {
        download(&dir, &c, limit, &name, size).unwrap();
    }));
}

#[test]
fn a_download_landing_during_a_measuring_stays_counted() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("old"), [0u8; 100]).unwrap();
    let cell = Arc::new(QuotaCell::default());
    land_in_the_gap(d.path(), &cell, LIMIT, "a.bin", 3000);
    // B measures (the folder holds only `old`); A lands before B stores.
    cell.ensure_counted(d.path(), &[]).unwrap();
    assert_eq!(cell.reserved(), 0);
    assert_eq!(cell.stored(), on_disk(d.path()));
    assert_eq!(cell.stored(), 100 + 3000 + 2 * ENTRY);
}

#[test]
fn a_download_landing_while_a_folder_opens_stays_counted() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("old"), [0u8; 100]).unwrap();
    let cell = Arc::new(QuotaCell::default());
    land_in_the_gap(d.path(), &cell, LIMIT, "a.bin", 3000);
    let f = Folder::open(d.path(), cell.clone(), LIMIT).unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
    assert_eq!(cell.stored(), 100 + 3000 + 2 * ENTRY);
    // And the folder keeps the count from here.
    f.write("w", 0, b"abc").unwrap();
    assert_eq!(cell.stored(), on_disk(d.path()));
}

#[test]
fn orphan_part_files_are_removed_when_a_plugin_starts() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("dead.part"), vec![1u8; 5000]).unwrap();
    std::fs::write(d.path().join("keep.bin"), vec![1u8; 100]).unwrap();
    std::fs::write(d.path().join("busy.part"), vec![1u8; 10]).unwrap();
    // A link of that name goes itself, never what it points to.
    let target = d.path().join("target.txt");
    std::fs::write(&target, b"safe").unwrap();
    symlink(&target, d.path().join("link.part")).unwrap();
    let cell = Arc::new(QuotaCell::default());
    let f =
        Folder::open_sweeping(d.path(), cell.clone(), LIMIT, &["busy.part".to_string()]).unwrap();
    assert!(!d.path().join("dead.part").exists());
    assert!(!d.path().join("link.part").symlink_metadata().is_ok());
    assert_eq!(std::fs::read(&target).unwrap(), b"safe");
    assert!(d.path().join("busy.part").exists(), "a live download's");
    assert!(d.path().join("keep.bin").exists());
    // The count is what the disk holds now (the files that stay count).
    assert_eq!(f.size("keep.bin"), Some(100));
    drop(f);
}

#[test]
fn a_link_in_place_of_the_folder_is_an_engine_failure_naming_it() {
    let d = tempfile::tempdir().unwrap();
    let real = d.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let data = d.path().join("data");
    symlink(&real, &data).unwrap();
    let cell = Arc::new(QuotaCell::default());
    let Err(HostError::Failed(why)) = Folder::open(&data, cell, LIMIT) else {
        panic!("a link is refused")
    };
    assert!(why.contains(data.to_str().unwrap()), "{why}");
}

#[test]
fn old_folders_closing_do_not_switch_off_the_new_ones_count() {
    let d = tempfile::tempdir().unwrap();
    let cell = Arc::new(QuotaCell::default());
    let old = Folder::open(d.path(), cell.clone(), LIMIT).unwrap();
    let new = Folder::open(d.path(), cell.clone(), LIMIT).unwrap();
    drop(old);
    new.write("a.bin", 0, &[1u8; 1000]).unwrap();
    drop(new);
    let again = Folder::open(d.path(), cell, LIMIT).unwrap();
    assert_eq!(again.size("a.bin"), Some(1000));
}
