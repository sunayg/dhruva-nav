// SPDX-License-Identifier: GPL-3.0-or-later

use dhruva_cm93::{Level, cell_index, cell_origin, cell_rel_path, cells_meeting, level_for_zoom};
use dhruva_core::Bounds;
use std::path::Path;

#[test]
fn zoom_to_level_table() {
    use Level::*;
    // (z, detail 0, detail -5, detail +5), from OpenCPN's formula.
    let table: [(u8, Level, Level, Level); 21] = [
        (0, Z, Z, Z),
        (1, Z, Z, Z),
        (2, Z, Z, Z),
        (3, Z, Z, Z),
        (4, Z, Z, Z),
        (5, Z, Z, A),
        (6, Z, Z, A),
        (7, A, A, A),
        (8, A, A, B),
        (9, B, B, C),
        (10, B, B, D),
        (11, C, B, D),
        (12, D, C, E),
        (13, D, D, F),
        (14, E, E, F),
        (15, F, E, G),
        (16, F, F, G),
        (17, G, F, G),
        (18, G, G, G),
        (19, G, G, G),
        (20, G, G, G),
    ];
    for (z, d0, dm, dp) in table {
        assert_eq!(level_for_zoom(z, 0), d0, "z {z} detail 0");
        assert_eq!(level_for_zoom(z, -5), dm, "z {z} detail -5");
        assert_eq!(level_for_zoom(z, 5), dp, "z {z} detail +5");
    }
    // Out-of-range detail is clamped; extreme zoom does not panic.
    assert_eq!(level_for_zoom(12, 100), level_for_zoom(12, 5));
    assert_eq!(level_for_zoom(12, -100), level_for_zoom(12, -5));
    // Absurd zoom is only required not to panic.
    for z in [0u8, 100, 255] {
        for d in [i8::MIN, -1, 0, 1, i8::MAX] {
            let _ = level_for_zoom(z, d);
        }
    }
}

#[test]
fn level_values() {
    let scales = [
        20_000_000, 3_000_000, 1_000_000, 200_000, 100_000, 50_000, 20_000, 7_500,
    ];
    let dvals = [120, 60, 30, 12, 3, 1, 1, 1];
    for (i, l) in Level::ALL.iter().enumerate() {
        assert_eq!(l.scale(), scales[i]);
        assert_eq!(l.dval(), dvals[i]);
        assert_eq!(Level::from_letter(l.letter()), Some(*l));
        assert_eq!(
            Level::from_letter(l.letter().to_ascii_lowercase()),
            Some(*l)
        );
        assert_eq!(
            l.coarser(),
            if i == 0 {
                None
            } else {
                Some(Level::ALL[i - 1])
            }
        );
    }
    assert_eq!(Level::G.letter(), 'G');
    assert_eq!(Level::from_letter('H'), None);
    assert_eq!(Level::from_letter('1'), None);
}

#[test]
fn cell_index_matches_real_names() {
    // lat 40.1, lon -75.3, level E (dval 1), through Get_CM93_CellIndex:
    //   lon1 = (-75.3 + 360) * 3 = 854.1  -> floor 854
    //   lat1 = 40.1 * 3 + 270 - 30 = 360.3 -> floor 360, + 30 = 390
    //   index = 390 * 10000 + 854 = 3_900_854
    // Path (loadsubcell): ilat 390, ilon 854; jlat 390, jlon 854;
    //   latroot = ((390-30)/60)*60 + 30 = 390; lonroot = (854/60)*60 = 840.
    let i = cell_index(40.1, -75.3, Level::E);
    assert_eq!(i, 3_900_854);
    assert_eq!(
        cell_rel_path(i, Level::E, '0'),
        Path::new("03900840/E/03900854.E")
    );
    assert_eq!(
        cell_rel_path(i, Level::E, 'A'),
        Path::new("03900840/E/A3900854.E")
    );
}

#[test]
fn coarse_levels_snap_to_their_cell() {
    // Level A (dval 60): lon1 854.1 / 60 = 14 -> 840; lat 360.3/60 = 6 -> 360 + 30.
    assert_eq!(cell_index(40.1, -75.3, Level::A), 3_900_840);
    assert_eq!(
        cell_rel_path(3_900_840, Level::A, '0'),
        Path::new("03900840/A/03900840.A")
    );
}

#[test]
fn cells_meeting_across_180_and_at_80n() {
    for l in Level::ALL {
        // Across 180.
        let b = Bounds {
            south: 10.0,
            west: 179.5,
            north: 10.5,
            east: -179.5,
        };
        let v = cells_meeting(&b, l);
        assert!(!v.is_empty());
        // Both sides of the date line are covered. A Z cell is 40 degrees
        // wide and starts at 160, so it holds both sides itself.
        assert!(v.contains(&cell_index(10.2, 179.7, l)), "{l:?} east side");
        assert!(v.contains(&cell_index(10.2, -179.7, l)), "{l:?} west side");
        // At and above 80 N.
        let top = Bounds {
            south: 79.9,
            west: 0.0,
            north: 90.0,
            east: 1.0,
        };
        let v = cells_meeting(&top, l);
        assert!(!v.is_empty());
        for &i in &v {
            let (lat, _) = cell_origin(i, l);
            assert!((-80.0..80.0).contains(&lat), "{l:?} lat {lat}");
            assert!(i / 10000 >= 30 && i % 10000 < 1080);
        }
        // Wholly outside the band.
        assert!(
            cells_meeting(
                &Bounds {
                    south: 85.0,
                    west: 0.0,
                    north: 90.0,
                    east: 1.0
                },
                l
            )
            .is_empty()
        );
        assert!(
            cells_meeting(
                &Bounds {
                    south: -90.0,
                    west: 0.0,
                    north: -85.0,
                    east: 1.0
                },
                l
            )
            .is_empty()
        );
        // South above north, and non-finite.
        assert!(
            cells_meeting(
                &Bounds {
                    south: 5.0,
                    west: 0.0,
                    north: 4.0,
                    east: 1.0
                },
                l
            )
            .is_empty()
        );
        assert!(
            cells_meeting(
                &Bounds {
                    south: f64::NAN,
                    west: 0.0,
                    north: 4.0,
                    east: 1.0
                },
                l
            )
            .is_empty()
        );
        assert!(
            cells_meeting(
                &Bounds {
                    south: 0.0,
                    west: f64::NAN,
                    north: 4.0,
                    east: 1.0
                },
                l
            )
            .is_empty()
        );
        assert!(
            cells_meeting(
                &Bounds {
                    south: 0.0,
                    west: 0.0,
                    north: f64::INFINITY,
                    east: 1.0
                },
                l
            )
            .is_empty()
        );
        // Sorted, no repeats.
        let mut s = cells_meeting(
            &Bounds {
                south: 10.0,
                west: 179.0,
                north: 12.0,
                east: -179.0,
            },
            l,
        );
        let n = s.len();
        s.sort_unstable();
        s.dedup();
        assert_eq!(s.len(), n);
    }
}

#[test]
fn cell_index_never_panics_and_stays_in_band() {
    let odd = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -90.0,
        90.0,
        -80.0,
        80.0,
        79.99999,
        -180.0,
        180.0,
        540.0,
        -540.0,
        1e300,
        -1e300,
        0.0,
    ];
    for l in Level::ALL {
        for &lat in &odd {
            for &lon in &odd {
                let i = cell_index(lat, lon, l);
                let _ = cell_rel_path(i, l, '0');
                let _ = cell_origin(i, l);
                if lat.is_finite() && lon.is_finite() {
                    assert!(
                        i / 10000 >= 30 && i / 10000 <= 30 + 480,
                        "{l:?} {lat} {lon} -> {i}"
                    );
                    assert!(i % 10000 < 1080, "{l:?} {lat} {lon} -> {i}");
                    let (olat, olon) = cell_origin(i, l);
                    assert!((-80.0..80.0).contains(&olat));
                    assert!((-180.0..180.0).contains(&olon));
                } else {
                    assert_eq!(i, 0);
                }
            }
        }
        // Any box built from odd numbers must not panic either (a whole-world
        // box at G is half a million cells, so only the coarser levels).
        for &a in odd.iter().filter(|_| l <= Level::D) {
            for &b in &odd {
                let _ = cells_meeting(
                    &Bounds {
                        south: a,
                        west: b,
                        north: b,
                        east: a,
                    },
                    l,
                );
            }
        }
    }
    // lon 180 and -180 are the same meridian.
    assert_eq!(
        cell_index(10.0, 180.0, Level::E),
        cell_index(10.0, -180.0, Level::E)
    );
    // Lat 90 clamps to the top row.
    assert_eq!(
        cell_index(90.0, 0.0, Level::E),
        cell_index(79.99999, 0.0, Level::E)
    );
    assert_eq!(
        cell_index(-90.0, 0.0, Level::E),
        cell_index(-80.0, 0.0, Level::E)
    );
}

#[test]
fn origin_round_trips() {
    for l in Level::ALL {
        let half = l.dval() as f64 / 3.0 / 2.0;
        // Every cell in a strip across the band and across the date line.
        let b = Bounds {
            south: -80.0,
            west: 170.0,
            north: 79.99999,
            east: -170.0,
        };
        let cells = cells_meeting(&b, l);
        assert!(!cells.is_empty());
        for i in cells {
            let (lat, lon) = cell_origin(i, l);
            assert!((-180.0..180.0).contains(&lon), "{l:?} {i} lon {lon}");
            assert_eq!(cell_index(lat + half, lon + half, l), i, "{l:?} {i}");
        }
    }
    // Spot checks.
    let (lat, lon) = cell_origin(3_900_854, Level::E);
    assert!((lat - 40.0).abs() < 1e-9);
    assert!((lon - (854.0 / 3.0 - 360.0)).abs() < 1e-9);
}

#[test]
fn whole_world_box_is_bounded() {
    // 160 degrees of band / 40 degrees per Z cell = 4 rows; 9 columns.
    let b = Bounds {
        south: -90.0,
        west: -180.0,
        north: 90.0,
        east: 180.0,
    };
    assert_eq!(cells_meeting(&b, Level::Z).len(), 4 * 9);
    // A span of 360 or more is the whole ring, once.
    let b = Bounds {
        south: -90.0,
        west: -540.0,
        north: 90.0,
        east: 540.0,
    };
    assert_eq!(cells_meeting(&b, Level::Z).len(), 4 * 9);
    // A zero-width box is one column.
    let b = Bounds {
        south: -90.0,
        west: 170.0,
        north: 90.0,
        east: 170.0,
    };
    assert_eq!(cells_meeting(&b, Level::Z).len(), 4);
}
