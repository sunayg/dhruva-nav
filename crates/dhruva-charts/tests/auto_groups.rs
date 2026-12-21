// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};

use dhruva_charts::auto_groups::{auto_group_folder, auto_group_id, auto_groups, is_auto};
use dhruva_charts::{ChartInfo, ChartKind};
use dhruva_core::Bounds;

fn chart(path: &str, kind: ChartKind) -> ChartInfo {
    ChartInfo {
        path: PathBuf::from(path),
        name: path.to_owned(),
        kind,
        bounds: Bounds {
            south: 0.0,
            west: 0.0,
            north: 1.0,
            east: 1.0,
        },
        scale: 50_000,
    }
}

fn run(dirs: &[&str], charts: &[ChartInfo]) -> Vec<(String, String)> {
    let dirs: Vec<PathBuf> = dirs.iter().map(PathBuf::from).collect();
    let refs: Vec<&ChartInfo> = charts.iter().collect();
    auto_groups(&dirs, &refs)
        .into_iter()
        .map(|g| {
            assert_eq!(g.elements.len(), 1);
            assert!(g.elements[0].excluded.is_empty());
            assert_eq!(g.id, auto_group_id(&g.elements[0].path));
            (g.name, g.id)
        })
        .collect()
}

fn names(dirs: &[&str], charts: &[ChartInfo]) -> Vec<String> {
    run(dirs, charts).into_iter().map(|(n, _)| n).collect()
}

fn enc_cells(n: usize) -> Vec<ChartInfo> {
    (0..n)
        .map(|i| {
            let c = format!("US5A{i:02}");
            chart(&format!("/enc/{c}/ENC_ROOT/{c}/{c}.000"), ChartKind::Enc)
        })
        .collect()
}

#[test]
fn folder_and_three_subfolders() {
    let charts = [
        chart("/c/KAP/a.kap", ChartKind::Bsb),
        chart("/c/MBTiles/b.mbtiles", ChartKind::MbTiles),
        chart("/c/Sat/x/c.mbtiles", ChartKind::MbTiles),
    ];
    assert_eq!(names(&["/c"], &charts), ["c", "KAP", "MBTiles", "Sat"]);
}

#[test]
fn eleven_subfolders_give_only_the_folder() {
    assert_eq!(run(&["/enc"], &enc_cells(11)).len(), 1);
}

#[test]
fn ten_subfolders_give_all() {
    assert_eq!(run(&["/enc"], &enc_cells(10)).len(), 11);
}

#[test]
fn base_maps_and_empty_folders_give_none() {
    let charts = [chart("/c/world.shp", ChartKind::Basemap)];
    assert!(run(&["/c", "/empty"], &charts).is_empty());
}

#[test]
fn same_folder_twice_gives_one() {
    let charts = [chart("/c/a.kap", ChartKind::Bsb)];
    assert_eq!(run(&["/c", "/c/"], &charts).len(), 1);
}

#[test]
fn later_folder_with_no_charts_gives_none() {
    let charts = [chart("/a/KAP/a.kap", ChartKind::Bsb)];
    assert_eq!(names(&["/a", "/b"], &charts), ["a", "KAP"]);
}

#[test]
fn name_clash_takes_parent() {
    let charts = [
        chart("/x/Bahamas/KAP/a.kap", ChartKind::Bsb),
        chart("/x/Maine/KAP/b.kap", ChartKind::Bsb),
    ];
    assert_eq!(
        names(&["/x/Bahamas/KAP", "/x/Maine/KAP"], &charts),
        ["Bahamas/KAP", "Maine/KAP"]
    );
}

#[test]
fn root_uses_full_path() {
    let charts = [chart("/a.kap", ChartKind::Bsb)];
    // A chart directly in the root has no subfolder, so only the root group.
    assert_eq!(names(&["/"], &charts), ["/"]);
}

#[test]
fn order_follows_dirs_then_subfolders_by_name() {
    let charts = [
        chart("/b/Zed/z.kap", ChartKind::Bsb),
        chart("/b/Alpha/a.kap", ChartKind::Bsb),
        chart("/a/m.kap", ChartKind::Bsb),
    ];
    assert_eq!(names(&["/b", "/a"], &charts), ["b", "Alpha", "Zed", "a"]);
}

#[test]
fn overlapping_dirs_emit_a_folder_once() {
    let charts = [chart("/c/KAP/a.kap", ChartKind::Bsb)];
    let got = run(&["/c", "/c/KAP"], &charts);
    assert_eq!(got.len(), 2);
    assert_eq!(got[1].0, "KAP");
}

#[test]
fn chart_sharing_only_a_name_prefix_is_not_under_the_dir() {
    let charts = [chart("/cc/a.kap", ChartKind::Bsb)];
    assert!(run(&["/c"], &charts).is_empty());
}

#[test]
fn id_round_trips() {
    for p in ["/c", "/c/KAP", "/"] {
        let p = Path::new(p);
        let id = auto_group_id(p);
        assert!(is_auto(&id));
        assert_eq!(auto_group_folder(&id), Some(p.to_path_buf()));
    }
    assert_eq!(auto_group_id(Path::new("/c/./KAP/")), "auto:/c/KAP");
    assert!(!is_auto("user1"));
    assert_eq!(auto_group_folder("user1"), None);
}
