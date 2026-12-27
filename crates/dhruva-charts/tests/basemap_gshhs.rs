// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "support/gshhs_writer.rs"]
mod gshhs_writer;

use dhruva_charts::palette::land;
use dhruva_charts::{ChartError, ChartKind, ChartSource, GshhsBasemap};
use dhruva_core::{ColourMode, LatLon, TileId, lonlat_to_world_px};
use gshhs_writer::{Cell, HEADER_BYTES, cell_index, land_square, square, write_gshhs};
use std::collections::BTreeMap;
use std::path::Path;
use tempfile::TempDir;
use tiny_skia::Pixmap;

fn tile_at(lat: f64, lon: f64, z: u8) -> (TileId, u32, u32) {
    let (x, y) = lonlat_to_world_px(LatLon { lat, lon }, z);
    let t = TileId {
        z,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    };
    (
        t,
        (x - f64::from(t.x) * 256.0) as u32,
        (y - f64::from(t.y) * 256.0) as u32,
    )
}

fn render(bm: &GshhsBasemap, t: TileId, mode: ColourMode) -> Pixmap {
    let mut px = Pixmap::new(256, 256).unwrap();
    bm.render_into(t, mode, &mut px).unwrap();
    px
}

fn rgba(px: &Pixmap, x: u32, y: u32) -> [u8; 4] {
    let c = px.pixel(x, y).unwrap();
    [c.red(), c.green(), c.blue(), c.alpha()]
}

fn island() -> BTreeMap<(i32, i32), Cell> {
    land_square(10.0, 70.0, 11.0, 71.0)
}

fn island_dir() -> TempDir {
    let d = TempDir::new().unwrap();
    write_gshhs(&d.path().join("poly-c-1.dat"), &island());
    d
}

fn is_land(bm: &GshhsBasemap, lat: f64, lon: f64, z: u8) -> bool {
    let (t, x, y) = tile_at(lat, lon, z);
    let px = render(bm, t, ColourMode::Day);
    match rgba(&px, x, y) {
        c if c == land(ColourMode::Day) => true,
        [0, 0, 0, 0] => false,
        c => panic!("unexpected pixel {c:?}"),
    }
}

#[test]
fn island_centre_is_land() {
    let d = island_dir();
    let bm = GshhsBasemap::open(d.path()).unwrap();
    assert!(is_land(&bm, 10.5, 70.5, 6));
}

#[test]
fn open_sea_untouched() {
    let d = island_dir();
    let bm = GshhsBasemap::open(d.path()).unwrap();
    let (t, _, _) = tile_at(0.0, 60.0, 6);
    assert!(
        render(&bm, t, ColourMode::Day)
            .data()
            .iter()
            .all(|&b| b == 0)
    );
    // Beside the island, same tile: sea pixel stays clear.
    assert!(!is_land(&bm, 10.5, 69.0, 8));
}

#[test]
fn night_colours() {
    let d = island_dir();
    let bm = GshhsBasemap::open(d.path()).unwrap();
    let (t, x, y) = tile_at(10.5, 70.5, 6);
    assert_eq!(
        rgba(&render(&bm, t, ColourMode::Night), x, y),
        land(ColourMode::Night)
    );
}

#[test]
fn empty_dir_is_error() {
    let d = TempDir::new().unwrap();
    assert!(matches!(
        GshhsBasemap::open(d.path()),
        Err(ChartError::Unsupported(_))
    ));
}

#[test]
fn info_describes_world_basemap() {
    let d = island_dir();
    let bm = GshhsBasemap::open(d.path()).unwrap();
    let i = bm.info();
    assert_eq!(i.kind, ChartKind::Basemap);
    assert_eq!(i.scale, u32::MAX);
    assert_eq!((i.bounds.west, i.bounds.east), (-180.0, 180.0));
    assert!(i.bounds.south <= -85.0 && i.bounds.north >= 85.0);
}

/// Land cell with a lake (list 2) holding an island (list 3) holding a pond
/// (list 4): each nesting level flips between land and sea.
#[test]
fn lake_island_and_pond_nest() {
    let d = TempDir::new().unwrap();
    let mut cell = Cell::default();
    cell.lists[0].push(square(10.0, 70.0, 11.0, 71.0));
    cell.lists[1].push(square(10.1, 70.1, 10.9, 70.9));
    cell.lists[2].push(square(10.3, 70.3, 10.7, 70.7));
    cell.lists[3].push(square(10.45, 70.45, 10.55, 70.55));
    write_gshhs(
        &d.path().join("poly-c-1.dat"),
        &BTreeMap::from([((10, 70), cell)]),
    );
    let bm = GshhsBasemap::open(d.path()).unwrap();
    assert!(is_land(&bm, 10.05, 70.05, 9), "land rim");
    assert!(!is_land(&bm, 10.2, 70.5, 9), "lake");
    assert!(is_land(&bm, 10.35, 70.5, 9), "island in lake");
    assert!(!is_land(&bm, 10.5, 70.5, 9), "pond on island");
}

/// The real files hold four lists per cell; OpenCPN's fifth read runs into the
/// next cell. A cell's drawing must not include its north neighbour's land.
#[test]
fn does_not_read_past_a_cells_four_lists() {
    let d = TempDir::new().unwrap();
    // Land only in the cell north of the probe point.
    write_gshhs(
        &d.path().join("poly-c-1.dat"),
        &land_square(11.0, 70.0, 12.0, 71.0),
    );
    let bm = GshhsBasemap::open(d.path()).unwrap();
    assert!(!is_land(&bm, 10.5, 70.5, 9));
    assert!(is_land(&bm, 11.5, 70.5, 9));
}

#[test]
fn western_hemisphere_and_antimeridian() {
    let d = TempDir::new().unwrap();
    let mut cells = land_square(40.0, -80.0, 41.0, -79.0);
    cells.extend(land_square(-1.0, 179.0, 0.0, 180.0));
    cells.extend(land_square(-1.0, -180.0, 0.0, -179.0));
    write_gshhs(&d.path().join("poly-c-1.dat"), &cells);
    let bm = GshhsBasemap::open(d.path()).unwrap();
    assert!(is_land(&bm, 40.5, -79.5, 9));
    assert!(is_land(&bm, -0.5, 179.5, 9));
    assert!(is_land(&bm, -0.5, -179.5, 9));
    assert!(!is_land(&bm, 40.5, 80.5, 9));
}

/// Coarse `c` is a big square; fine `f` is only a small square at its centre.
/// A zoom-12 tile uses `f`; a zoom-3 tile uses `c`.
#[test]
fn uses_finer_level_when_zoomed_in() {
    let d = TempDir::new().unwrap();
    write_gshhs(
        &d.path().join("poly-c-1.dat"),
        &land_square(10.0, 70.0, 12.0, 72.0),
    );
    write_gshhs(
        &d.path().join("poly-f-1.dat"),
        &land_square(10.9, 70.9, 11.1, 71.1),
    );
    let bm = GshhsBasemap::open(d.path()).unwrap();
    // Land in `c`, sea in `f`: 0.5 degrees from the centre.
    assert!(!is_land(&bm, 11.0, 70.3, 12));
    assert!(is_land(&bm, 11.0, 71.0, 12));
    assert!(is_land(&bm, 11.0, 70.3, 3));
}

#[test]
fn falls_back_to_nearest_available_level() {
    // Only `c` exists: any zoom uses it.
    let d = island_dir();
    let bm = GshhsBasemap::open(d.path()).unwrap();
    assert!(is_land(&bm, 10.5, 70.5, 18));
    // Only `h`: even a world view uses it.
    let d = TempDir::new().unwrap();
    write_gshhs(&d.path().join("poly-h-1.dat"), &island());
    let bm = GshhsBasemap::open(d.path()).unwrap();
    assert!(is_land(&bm, 10.5, 70.5, 3));
    assert!(is_land(&bm, 10.5, 70.5, 18));
}

fn render_err(d: &Path, lat: f64, lon: f64, z: u8) -> Option<ChartError> {
    let bm = match GshhsBasemap::open(d) {
        Ok(b) => b,
        Err(e) => return Some(e),
    };
    let (t, _, _) = tile_at(lat, lon, z);
    let mut px = Pixmap::new(256, 256).unwrap();
    bm.render_into(t, ColourMode::Day, &mut px).err()
}

#[test]
fn truncated_file_is_corrupt_not_panic() {
    // Cut inside the offset table.
    let d = island_dir();
    let p = d.path().join("poly-c-1.dat");
    let b = std::fs::read(&p).unwrap();
    std::fs::write(&p, &b[..HEADER_BYTES + 1000]).unwrap();
    assert!(matches!(
        render_err(d.path(), 10.5, 70.5, 6),
        Some(ChartError::Corrupt(_))
    ));
    // Cut inside the island's cell data.
    let d = island_dir();
    let p = d.path().join("poly-c-1.dat");
    let off = write_gshhs(&p, &island())[&(10, 70)];
    let b = std::fs::read(&p).unwrap();
    std::fs::write(&p, &b[..off + 30]).unwrap();
    assert!(matches!(
        render_err(d.path(), 10.5, 70.5, 6),
        Some(ChartError::Corrupt(_))
    ));
    // Shorter than the header; and garbage.
    for junk in [
        &b[..10],
        &b"this is not a gshhs file at all, no way, none"[..],
    ] {
        std::fs::write(&p, junk).unwrap();
        assert!(matches!(
            render_err(d.path(), 10.5, 70.5, 6),
            Some(ChartError::Corrupt(_))
        ));
    }
}

#[test]
fn hostile_counts_are_corrupt_not_panic() {
    let d = island_dir();
    let p = d.path().join("poly-c-1.dat");
    let off = write_gshhs(&p, &island())[&(10, 70)];
    let mut b = std::fs::read(&p).unwrap();
    // Contour count and then vertex count of the first list, in turn.
    for (at, v) in [
        (off, i32::MAX),
        (off, -1),
        (off + 8, i32::MAX),
        (off + 8, -5),
    ] {
        let mut c = b.clone();
        c[at..at + 4].copy_from_slice(&v.to_le_bytes());
        std::fs::write(&p, c).unwrap();
        assert!(matches!(
            render_err(d.path(), 10.5, 70.5, 6),
            Some(ChartError::Corrupt(_))
        ));
    }
    // Offset pointing outside the file, and into the table.
    for v in [i32::MAX, -4, 20] {
        let mut c = b.clone();
        let at = HEADER_BYTES + cell_index(10, 70) * 4;
        c[at..at + 4].copy_from_slice(&v.to_le_bytes());
        std::fs::write(&p, c).unwrap();
        assert!(matches!(
            render_err(d.path(), 10.5, 70.5, 6),
            Some(ChartError::Corrupt(_))
        ));
    }
    // NaN coordinate.
    let at = off + 12; // first vertex lon, after list count, hole flag, vertex count
    b[at..at + 8].copy_from_slice(&f64::NAN.to_le_bytes());
    std::fs::write(&p, b).unwrap();
    assert!(matches!(
        render_err(d.path(), 10.5, 70.5, 6),
        Some(ChartError::Corrupt(_))
    ));
}

/// Two islands in different cells; the second one's data is destroyed. A tile
/// over only the first renders; a tile over the second reports corruption. So
/// only the cells a tile needs are read.
#[test]
fn reads_only_needed_cells() {
    let d = TempDir::new().unwrap();
    let mut cells = island();
    cells.extend(land_square(-30.0, 20.0, -29.0, 21.0));
    let p = d.path().join("poly-c-1.dat");
    let off = write_gshhs(&p, &cells)[&(-30, 20)];
    let mut b = std::fs::read(&p).unwrap();
    for x in &mut b[off..off + 40] {
        *x = 0xFF;
    }
    std::fs::write(&p, b).unwrap();
    let bm = GshhsBasemap::open(d.path()).unwrap();
    assert!(is_land(&bm, 10.5, 70.5, 6));
    let (t, _, _) = tile_at(-29.5, 20.5, 6);
    let mut px = Pixmap::new(256, 256).unwrap();
    assert!(matches!(
        bm.render_into(t, ColourMode::Day, &mut px),
        Err(ChartError::Corrupt(_))
    ));
}

#[test]
fn wrong_canvas_size_is_unsupported() {
    let d = island_dir();
    let bm = GshhsBasemap::open(d.path()).unwrap();
    let mut px = Pixmap::new(128, 128).unwrap();
    let t = TileId { z: 3, x: 0, y: 0 };
    assert!(matches!(
        bm.render_into(t, ColourMode::Day, &mut px),
        Err(ChartError::Unsupported(_))
    ));
}

/// Real OpenCPN sample, not committed: `GSHHG_DIR=/path cargo test -- --ignored`.
#[test]
#[ignore]
fn real_data_mumbai_is_land_and_sea() {
    let dir = std::env::var("GSHHG_DIR").expect("set GSHHG_DIR to a folder with poly-*-1.dat");
    let bm = GshhsBasemap::open(Path::new(&dir)).unwrap();
    // Central Mumbai peninsula tip area is land; the Arabian Sea off it is not.
    assert!(is_land(&bm, 19.2, 72.9, 10), "inland Mumbai");
    assert!(!is_land(&bm, 18.9, 72.2, 10), "sea west of Mumbai");
}

/// A cell claiming a contour far over the size cap, in a file big enough to
/// hold it, is refused by the cap (not by the file-length check) before any
/// buffer for it is made.
#[test]
fn oversized_cell_is_corrupt_without_allocating() {
    let d = island_dir();
    let p = d.path().join("poly-c-1.dat");
    let off = write_gshhs(&p, &island())[&(10, 70)];
    let mut b = std::fs::read(&p).unwrap();
    // 2 million vertices = 32 MB, over the 8 MB cap; pad the file to hold it.
    b[off + 8..off + 12].copy_from_slice(&2_000_000i32.to_le_bytes());
    b.resize(b.len() + 33_000_000, 0);
    std::fs::write(&p, b).unwrap();
    match render_err(d.path(), 10.5, 70.5, 6) {
        Some(ChartError::Corrupt(m)) => assert!(m.contains("too large"), "{m}"),
        other => panic!("expected Corrupt, got {other:?}"),
    }
}

/// Make `p` unreadable. False where that has no effect (running as root):
/// the caller then skips its check.
#[cfg(unix)]
fn make_unreadable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o000)).unwrap();
    std::fs::File::open(p).is_err()
}

/// A level file the app may see but not read (Android shared storage
/// without file access, issue #108) fails the open, so the folder is
/// reported and skipped instead of standing in as a base map that draws
/// nothing at that level's zooms.
#[cfg(unix)]
#[test]
fn unreadable_level_file_fails_the_open() {
    let d = island_dir();
    let fine = d.path().join("poly-i-1.dat");
    write_gshhs(&fine, &island());
    if !make_unreadable(&fine) {
        return;
    }
    assert!(matches!(
        GshhsBasemap::open(d.path()),
        Err(ChartError::Io(_))
    ));
}

/// A level file that is not a GSHHG file fails the open too.
#[test]
fn damaged_level_header_fails_the_open() {
    let d = island_dir();
    std::fs::write(d.path().join("poly-h-1.dat"), b"not a gshhs file").unwrap();
    assert!(matches!(
        GshhsBasemap::open(d.path()),
        Err(ChartError::Corrupt(_))
    ));
}
