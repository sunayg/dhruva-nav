// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "support/s57_writer.rs"]
mod s57_writer;

#[test]
fn estimated_bytes_is_at_least_the_prepared_file() {
    let f = fixture(CellSpec::default());
    let cell = open_prepared(&f.cell, &f.cache).unwrap();
    let dpc = std::fs::metadata(&dpc_files(&f.cache)[0]).unwrap().len() as usize;
    let est = cell.estimated_bytes();
    // In memory a cell takes more room than its compact file (the 64 x 64
    // grid index alone is about 100 kB), but not wildly more.
    assert!(est >= dpc, "{est} < {dpc}");
    assert!(est < 512 * 1024, "{est} vs {dpc}");
}

use dhruva_core::{Bounds, LatLon};
use dhruva_s57::{
    CellArea, CellSource, S57Cell, UpdateIssueKind, open_prepared, prepared_meta, prune_prepared,
};
use s57_writer::{CellSpec, UpdateSpec, write_cell, write_update};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn dpc_files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "dpc"))
        .collect()
}

fn set_mtime(path: &Path, t: std::time::SystemTime) {
    let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(t).unwrap();
}

/// Replace the source with zeros of the same size and mtime: it no longer
/// parses, but looks unchanged to a size + mtime check.
fn blank_keeping_stat(path: &Path) {
    let meta = std::fs::metadata(path).unwrap();
    std::fs::write(path, vec![0u8; meta.len() as usize]).unwrap();
    set_mtime(path, meta.modified().unwrap());
    assert!(S57Cell::open(path).is_err());
}

struct Fixture {
    dir: tempfile::TempDir,
    cell: PathBuf,
    cache: PathBuf,
}

fn fixture(spec: CellSpec) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let cell = dir.path().join(format!("{}.000", spec.name));
    let cache = dir.path().join("cache");
    std::fs::create_dir(&cache).unwrap();
    write_cell(&cell, spec);
    Fixture { dir, cell, cache }
}

impl Fixture {
    fn update_path(&self, update: u32) -> PathBuf {
        self.dir.path().join(format!("DH5TEST1.{update:03}"))
    }

    /// Write update `update` of edition 7 with no records: it applies and
    /// only moves the update number on.
    fn write_update(&self, update: u32) {
        let spec = UpdateSpec {
            name: "DH5TEST1".into(),
            edition: 7,
            update,
            records: Vec::new(),
        };
        write_update(&self.update_path(update), &spec);
    }
}

/// Keep the `.dpc`'s prefix (magic, version, meta length, meta) and put
/// garbage where the cell was.
fn garble_cell_part(dpc: &Path) {
    let bytes = std::fs::read(dpc).unwrap();
    let meta_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut out = bytes[..16 + meta_len].to_vec();
    assert!(out.len() < bytes.len());
    out.extend_from_slice(b"not a cell at all");
    std::fs::write(dpc, out).unwrap();
}

#[test]
fn meta_read_without_features() {
    let f = fixture(CellSpec::default());
    let first = open_prepared(&f.cell, &f.cache).unwrap();
    garble_cell_part(&dpc_files(&f.cache)[0]);
    // A re-prepare would fail now: only the cached prefix can answer.
    blank_keeping_stat(&f.cell);
    let meta = prepared_meta(&f.cell, &f.cache).unwrap();
    assert_eq!(meta.name, "DH5TEST1");
    assert_eq!(meta.edition, 7);
    assert_eq!(meta.update, 0);
    assert_eq!(meta.scale(), 22_000);
    assert_eq!(meta.coverage, first.cell.coverage);
    assert_eq!(meta.bounds, first.cell.bounds);
    assert_eq!(meta, first.meta);
    assert_eq!(meta.sources.len(), 1);
    assert_eq!(meta.sources[0].file, "DH5TEST1.000");
}

#[test]
fn added_update_file_reprepares() {
    let f = fixture(CellSpec::default());
    assert_eq!(open_prepared(&f.cell, &f.cache).unwrap().cell.update, 0);
    f.write_update(1);
    let c = open_prepared(&f.cell, &f.cache).unwrap();
    assert_eq!(c.cell.update, 1);
    assert_eq!(c.meta.update, 1);
    assert_eq!(c.meta.sources.len(), 2);
    assert_eq!(prepared_meta(&f.cell, &f.cache).unwrap().update, 1);
}

#[test]
fn removed_update_file_reprepares() {
    let f = fixture(CellSpec::default());
    f.write_update(1);
    assert_eq!(open_prepared(&f.cell, &f.cache).unwrap().cell.update, 1);
    std::fs::remove_file(f.update_path(1)).unwrap();
    assert_eq!(open_prepared(&f.cell, &f.cache).unwrap().cell.update, 0);
    assert_eq!(prepared_meta(&f.cell, &f.cache).unwrap().update, 0);
}

#[test]
fn new_edition_reprepares() {
    let f = fixture(CellSpec::default());
    assert_eq!(prepared_meta(&f.cell, &f.cache).unwrap().edition, 7);
    let mtime = std::fs::metadata(&f.cell).unwrap().modified().unwrap();
    write_cell(
        &f.cell,
        CellSpec {
            edition: 8,
            ..CellSpec::default()
        },
    );
    set_mtime(&f.cell, mtime + Duration::from_secs(2));
    assert_eq!(prepared_meta(&f.cell, &f.cache).unwrap().edition, 8);
    assert_eq!(open_prepared(&f.cell, &f.cache).unwrap().cell.edition, 8);
}

#[test]
fn update_issues_survive_in_meta() {
    let f = fixture(CellSpec::default());
    // A leftover update of another edition: an issue that cannot heal.
    write_update(
        &f.update_path(1),
        &UpdateSpec {
            name: "DH5TEST1".into(),
            edition: 6,
            update: 1,
            records: Vec::new(),
        },
    );
    let first = prepared_meta(&f.cell, &f.cache).unwrap();
    assert_eq!(first.update_issues.len(), 1, "{:?}", first.update_issues);
    assert_eq!(first.update_issues[0].file, "DH5TEST1.001");
    assert_eq!(first.update_issues[0].kind, UpdateIssueKind::Ignored);
    let dpc = dpc_files(&f.cache).remove(0);
    let bytes = std::fs::read(&dpc).unwrap();
    // The second read is served by the cache: the base no longer parses.
    blank_keeping_stat(&f.cell);
    let second = prepared_meta(&f.cell, &f.cache).unwrap();
    assert_eq!(second.update_issues, first.update_issues);
    assert_eq!(std::fs::read(&dpc).unwrap(), bytes);
}

/// Set the permission bits of `path`.
fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn update_unreadable_once_heals_on_next_open() {
    // A read error can pass (a card slow to mount, a file still being
    // copied). The file's size and mtime do not change when it heals, so
    // a cell with a stale update must not be served from its `.dpc`. Both
    // ways of reading the cache are checked: the heal is seen by the
    // other one.
    type Read = fn(&Path, &Path) -> (u32, usize);
    let open: Read = |c, d| {
        let p = open_prepared(c, d).unwrap();
        (p.cell.update, p.meta.update_issues.len())
    };
    let meta: Read = |c, d| {
        let m = prepared_meta(c, d).unwrap();
        (m.update, m.update_issues.len())
    };
    for (first, then) in [(open, meta), (meta, open)] {
        let f = fixture(CellSpec::default());
        f.write_update(1);
        let path = f.update_path(1);
        let before = std::fs::metadata(&path).unwrap();
        chmod(&path, 0o000);
        if std::fs::File::open(&path).is_ok() {
            eprintln!("skipped: permissions are not enforced (root?)");
            chmod(&path, 0o644);
            return;
        }
        assert_eq!(first(&f.cell, &f.cache), (0, 1));
        let issue = &prepared_meta(&f.cell, &f.cache).unwrap().update_issues[0];
        assert_eq!(issue.kind, UpdateIssueKind::Stale);
        chmod(&path, 0o644);
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        assert_eq!(then(&f.cell, &f.cache), (1, 0));
        assert_eq!(first(&f.cell, &f.cache), (1, 0));
    }
}

#[test]
fn unstattable_update_does_not_fail_cell() {
    let f = fixture(CellSpec::default());
    // A dangling link: listed as an update file, but cannot be stat'ed.
    std::os::unix::fs::symlink(f.dir.path().join("gone"), f.update_path(1)).unwrap();
    let c = open_prepared(&f.cell, &f.cache).unwrap();
    assert_eq!(c.cell.update, 0);
    assert_eq!(c.meta.update_issues.len(), 1, "{:?}", c.meta.update_issues);
    assert_eq!(c.meta.update_issues[0].file, "DH5TEST1.001");
    let meta = prepared_meta(&f.cell, &f.cache).unwrap();
    assert_eq!(meta.update_issues, c.meta.update_issues);
    // Once the link points at a real update, the cell is prepared again.
    std::fs::remove_file(f.update_path(1)).unwrap();
    f.write_update(1);
    assert_eq!(prepared_meta(&f.cell, &f.cache).unwrap().update, 1);
}

#[test]
fn huge_meta_length_does_not_allocate() {
    let f = fixture(CellSpec::default());
    prepared_meta(&f.cell, &f.cache).unwrap();
    let dpc = dpc_files(&f.cache).remove(0);
    let mut bytes = std::fs::read(&dpc).unwrap();
    // A meta length of 60 MiB (under the cap) in a file of a few kB.
    bytes[12..16].copy_from_slice(&(60u32 << 20).to_le_bytes());
    bytes.truncate(64);
    std::fs::write(&dpc, &bytes).unwrap();
    let meta = prepared_meta(&f.cell, &f.cache).unwrap();
    assert_eq!(meta.name, "DH5TEST1");
    assert_eq!(
        open_prepared(&f.cell, &f.cache).unwrap().cell.name,
        "DH5TEST1"
    );
}

#[test]
fn prune_keeps_live_cells_and_own_temp() {
    let f = fixture(CellSpec::default());
    open_prepared(&f.cell, &f.cache).unwrap();
    let live = dpc_files(&f.cache).remove(0);
    let orphan = f.cache.join("0123456789abcdef.dpc");
    std::fs::write(&orphan, b"old").unwrap();
    let pid = std::process::id();
    let own_tmp = f.cache.join(format!("0123456789abcdef.{pid}.0.tmp"));
    let other_tmp = f
        .cache
        .join(format!("0123456789abcdef.{}.0.tmp", pid.wrapping_add(1)));
    std::fs::write(&own_tmp, b"half").unwrap();
    std::fs::write(&other_tmp, b"left over").unwrap();

    assert_eq!(prune_prepared(&f.cache, std::slice::from_ref(&f.cell)), 2);
    let mut left: Vec<PathBuf> = std::fs::read_dir(&f.cache)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    left.sort();
    let mut want = vec![live, own_tmp];
    want.sort();
    assert_eq!(left, want);
}

#[test]
fn prune_drops_cells_whose_source_is_gone() {
    let f = fixture(CellSpec::default());
    open_prepared(&f.cell, &f.cache).unwrap();
    std::fs::remove_file(&f.cell).unwrap();
    assert_eq!(prune_prepared(&f.cache, std::slice::from_ref(&f.cell)), 1);
    assert!(dpc_files(&f.cache).is_empty());
}

#[test]
fn second_open_uses_prepared_file() {
    let f = fixture(CellSpec::default());
    let first = open_prepared(&f.cell, &f.cache).unwrap();
    assert_eq!(dpc_files(&f.cache).len(), 1);
    blank_keeping_stat(&f.cell);
    let second = open_prepared(&f.cell, &f.cache).unwrap();
    assert_eq!(second.cell, first.cell);
}

#[test]
fn changed_source_is_reprepared() {
    let f = fixture(CellSpec {
        edition: 3,
        ..CellSpec::default()
    });
    assert_eq!(open_prepared(&f.cell, &f.cache).unwrap().cell.edition, 3);
    let mtime = std::fs::metadata(&f.cell).unwrap().modified().unwrap();
    write_cell(
        &f.cell,
        CellSpec {
            edition: 4,
            ..CellSpec::default()
        },
    );
    // The size may well be the same; make the mtime differ whatever the
    // clock's grain.
    set_mtime(&f.cell, mtime + Duration::from_secs(2));
    assert_eq!(open_prepared(&f.cell, &f.cache).unwrap().cell.edition, 4);
}

#[test]
fn corrupt_prepared_file_is_rebuilt() {
    let f = fixture(CellSpec::default());
    let first = open_prepared(&f.cell, &f.cache).unwrap();
    let dpc = dpc_files(&f.cache).remove(0);
    std::fs::write(&dpc, b"garbage").unwrap();
    let again = open_prepared(&f.cell, &f.cache).unwrap();
    assert_eq!(again.cell, first.cell);
    // The rebuilt file is good: it serves an open the source cannot.
    blank_keeping_stat(&f.cell);
    assert_eq!(open_prepared(&f.cell, &f.cache).unwrap().cell, first.cell);
}

#[test]
fn dpc_with_trailing_bytes_is_rebuilt() {
    let f = fixture(CellSpec::default());
    let first = open_prepared(&f.cell, &f.cache).unwrap();
    let dpc = dpc_files(&f.cache).remove(0);
    let good = std::fs::read(&dpc).unwrap();
    let mut bad = good.clone();
    bad.extend_from_slice(b"extra");
    std::fs::write(&dpc, &bad).unwrap();
    let again = open_prepared(&f.cell, &f.cache).unwrap();
    assert_eq!(again.cell, first.cell);
    assert_eq!(std::fs::read(&dpc).unwrap(), good);
}

#[test]
fn concurrent_prepares_of_one_cell_are_safe() {
    let f = fixture(CellSpec::default());
    let want = S57Cell::open(&f.cell).unwrap();
    for _ in 0..5 {
        for e in std::fs::read_dir(&f.cache).unwrap() {
            std::fs::remove_file(e.unwrap().path()).unwrap();
        }
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    let c = open_prepared(&f.cell, &f.cache).unwrap();
                    assert_eq!(c.cell, want);
                });
            }
        });
        assert_eq!(dpc_files(&f.cache).len(), 1);
        assert_eq!(
            std::fs::read_dir(&f.cache).unwrap().count(),
            1,
            "stray temp"
        );
    }
    // The final .dpc is whole: it serves an open the source cannot.
    blank_keeping_stat(&f.cell);
    assert_eq!(open_prepared(&f.cell, &f.cache).unwrap().cell, want);
}

#[test]
fn unwritable_cache_does_not_fail_open() {
    let f = fixture(CellSpec::default());
    let missing = f.cache.join("no/such/dir");
    let c = open_prepared(&f.cell, &missing).unwrap();
    assert!(!c.cell.features.is_empty());
}

fn b(south: f64, west: f64, north: f64, east: f64) -> Bounds {
    Bounds {
        south,
        west,
        north,
        east,
    }
}

#[test]
fn features_in_returns_only_intersecting() {
    let f = fixture(CellSpec::default());
    let p = open_prepared(&f.cell, &f.cache).unwrap();

    // Whole cell: every feature exactly once.
    assert_eq!(p.features_in(&p.cell.bounds).count(), p.cell.features.len());
    // Away from the cell: none.
    assert_eq!(p.features_in(&b(10.0, 10.0, 11.0, 11.0)).count(), 0);

    // A small box: exactly the features whose bounds intersect it.
    let q = b(40.045, -73.955, 40.055, -73.945);
    let got: Vec<_> = p.features_in(&q).collect();
    let want = p
        .cell
        .features
        .iter()
        .filter(|f| f.bounds.intersects(&q))
        .count();
    assert!(want > 0 && want < p.cell.features.len());
    assert_eq!(got.len(), want);
    assert!(got.iter().all(|f| f.bounds.intersects(&q)));
}

#[test]
fn depth_contours_are_listed_once_per_cell() {
    let f = fixture(CellSpec::default());
    let cell = open_prepared(&f.cell, &f.cache).unwrap();
    // The test cell's one DEPCNT has VALDCO 5.
    assert_eq!(cell.depth_contours_m(), &[5.0]);
    // Reopened from its .dpc: the same list.
    let again = open_prepared(&f.cell, &f.cache).unwrap();
    assert_eq!(again.depth_contours_m(), &[5.0]);
}

#[test]
fn query_crossing_180_is_handled() {
    let f = fixture(CellSpec::default());
    let p = open_prepared(&f.cell, &f.cache).unwrap();
    let n = p.cell.features.len();
    // Eastward from -74.5 across 180 to -80: covers the cell.
    let q = b(39.0, -74.5, 41.0, -80.0);
    assert!(q.west > q.east);
    assert_eq!(p.features_in(&q).count(), n);
    // Across 180 near 170..-170: does not reach it.
    assert_eq!(p.features_in(&b(39.0, 170.0, 41.0, -170.0)).count(), 0);
}

#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn real_cells_prepare_and_reopen_fast() {
    let root = std::env::var("DHRUVA_TEST_ENC").expect("DHRUVA_TEST_ENC");
    let cache = tempfile::tempdir().unwrap();
    let mut cells = Vec::new();
    for e in std::fs::read_dir(&root).unwrap() {
        let name = e.unwrap().file_name().to_string_lossy().into_owned();
        let path = Path::new(&root)
            .join(&name)
            .join("ENC_ROOT")
            .join(&name)
            .join(format!("{name}.000"));
        if path.exists() {
            cells.push(path);
        }
    }
    cells.sort();
    assert!(!cells.is_empty(), "no cells under {root}");
    for path in cells {
        let t = Instant::now();
        let first = open_prepared(&path, cache.path()).unwrap();
        let cold = t.elapsed();
        let t = Instant::now();
        let second = open_prepared(&path, cache.path()).unwrap();
        let warm = t.elapsed();
        let t = Instant::now();
        let meta = prepared_meta(&path, cache.path()).unwrap();
        let meta_warm = t.elapsed();
        assert_eq!(first.cell.features.len(), second.cell.features.len());
        assert_eq!(first.cell, second.cell);
        assert_eq!(meta, first.meta);
        assert_eq!(first.cell, S57Cell::open_updated(&path).unwrap());
        println!(
            "{} (update {}): {} features, cold {cold:?}, reopen {warm:?}, meta {meta_warm:?}",
            first.cell.name,
            first.cell.update,
            first.cell.features.len()
        );
    }
}

#[test]
fn grid_across_180_finds_features_on_both_sides() {
    let f = fixture(CellSpec {
        shift_deg: (-57.0, 253.95),
        ..CellSpec::default()
    });
    let p = open_prepared(&f.cell, &f.cache).unwrap();
    assert!(p.cell.bounds.west > p.cell.bounds.east);
    // The whole cell: every feature once.
    assert_eq!(p.features_in(&p.cell.bounds).count(), p.cell.features.len());
    // Each side of 180 finds the DEPARE and M_COVR, which cover both.
    for q in [
        b(-16.99, 179.96, -16.95, 179.99),
        b(-16.99, -179.99, -16.95, -179.96),
    ] {
        let got: Vec<_> = p.features_in(&q).map(|f| f.class.as_str()).collect();
        assert!(got.contains(&"DEPARE"), "{q:?}: {got:?}");
        assert!(got.contains(&"M_COVR"), "{q:?}: {got:?}");
    }
    // A box on the far side of the world finds nothing.
    assert_eq!(p.features_in(&b(-16.99, 0.0, -16.95, 10.0)).count(), 0);
}

/// Replace the `.dpc` of `f` with one holding `cell` and `meta`, keeping
/// the prefix (magic, version) and the stamps of the source file.
fn rewrite_dpc(dpc: &Path, meta: &dhruva_s57::CellMeta, cell: &S57Cell) {
    let old = std::fs::read(dpc).unwrap();
    let meta_bytes = postcard::to_stdvec(meta).unwrap();
    let mut out = old[..12].to_vec();
    out.extend_from_slice(&(meta_bytes.len() as u32).to_le_bytes());
    out.extend(meta_bytes);
    out.extend(postcard::to_stdvec(cell).unwrap());
    std::fs::write(dpc, out).unwrap();
}

#[test]
fn prepared_round_trip_keeps_source_and_areas() {
    let f = fixture(CellSpec::default());
    let first = open_prepared(&f.cell, &f.cache).unwrap();
    let mut cell = first.cell.clone();
    cell.source = CellSource::Cm93;
    cell.areas = vec![CellArea {
        key: "A0".into(),
        label: "Area 0".into(),
        ring_raw: vec![
            LatLon {
                lat: 40.0,
                lon: -74.0,
            },
            LatLon {
                lat: 40.1,
                lon: -74.0,
            },
            LatLon {
                lat: 40.1,
                lon: -73.9,
            },
            LatLon {
                lat: 40.0,
                lon: -74.0,
            },
        ],
        mid_lat: 40.05,
        offset_m: (12.5, -3.0),
        wgs_shift_m: Some((1.0, 2.0)),
    }];
    cell.features[0].area = Some(0);
    let mut meta = first.meta.clone();
    meta.source = CellSource::Cm93;
    rewrite_dpc(&dpc_files(&f.cache)[0], &meta, &cell);

    let back = open_prepared(&f.cell, &f.cache).unwrap();
    assert_eq!(back.cell, cell);
    assert_eq!(back.meta.source, CellSource::Cm93);
    assert_eq!(back.meta.rank_scale(), u32::MAX - 1);
    assert_eq!(back.cell.rank_scale(), u32::MAX - 1);
    assert_eq!(
        prepared_meta(&f.cell, &f.cache).unwrap().source,
        CellSource::Cm93
    );
}

#[test]
fn s57_meta_ranks_by_its_scale() {
    let f = fixture(CellSpec::default());
    let c = open_prepared(&f.cell, &f.cache).unwrap();
    assert_eq!(c.meta.source, CellSource::S57);
    assert_eq!(c.meta.rank_scale(), 22_000);
}
