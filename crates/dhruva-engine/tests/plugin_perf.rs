// SPDX-License-Identifier: GPL-3.0-or-later
//! Timing checks for the plugin system. They depend on the machine, so they
//! are not run in CI with the other tests: each is `#[ignore]`d. Run them in
//! a release build:
//!
//! ```text
//! cargo test --release -p dhruva-engine --test plugin_perf -- --ignored
//! ```
//!
//! The same cases are checked by shape and counters (no clock) in
//! `plugin_layers.rs`.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/layers_rig.rs"]
mod rig;

use std::time::{Duration, Instant};

use dhruva_engine::plugins::PluginState;
use dhruva_plugin_protocol::*;
use rig::*;

/// A tile must be back in the 500 ms budget, with room for a slow machine.
const TILE_LIMIT: Duration = Duration::from_millis(1500);

fn timed_tile(
    r: &Rig,
    lat: f64,
    lon: f64,
    z: u8,
) -> (Option<dhruva_s52::drawlist::DrawList>, Duration) {
    let (x, y, _, _) = tile_at(lat, lon, z);
    let start = Instant::now();
    let l = r.tile(A, RING, z, x, y);
    (l, start.elapsed())
}

#[test]
#[ignore = "timing: run with --release, see the header"]
fn self_crossing_star_tile_is_fast() {
    let r = Rig::with_real_budget(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![star(10_000, 4999, 20.0, 20.0, 2.0)])
        .unwrap();
    let (l, took) = timed_tile(&r, 20.0, 20.0, 5);
    assert!(l.is_some(), "the outline is drawn");
    assert!(took < TILE_LIMIT, "{took:?}");
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
#[ignore = "timing: run with --release, see the header"]
fn thousand_vertex_star_tile_is_fast() {
    let r = Rig::with_real_budget(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![star(1000, 499, 20.0, 20.0, 2.0)])
        .unwrap();
    let (l, took) = timed_tile(&r, 20.0, 20.0, 5);
    assert!(l.is_some());
    assert!(took < TILE_LIMIT, "{took:?}");
}

#[test]
#[ignore = "timing: run with --release, see the header"]
fn crossing_999_star_tile_is_fast() {
    let r = Rig::with_real_budget(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![star_at(999, 499, 20.0, 20.0, 2.0)])
        .unwrap();
    let (l, took) = timed_tile(&r, 20.0, 20.0, 5);
    assert!(l.is_some(), "the outline is drawn");
    assert!(took < TILE_LIMIT, "{took:?}");
}

#[test]
#[ignore = "timing: run with --release, see the header"]
fn slow_tile_gives_up_at_the_budget() {
    let r = Rig::with_real_budget(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, dots(3000, 10.0)).unwrap();
    // 3,000 features at 1 ms is 3 s of work; the budget is 100 ms.
    r.engine.plugin_set_tile_feature_delay_us(1000);
    r.engine.plugin_set_tile_budget_ms(100);
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    let start = Instant::now();
    let got = r.engine.plugin_layer_tile(A, RING, 6, x, y, PPM).unwrap();
    let took = start.elapsed();
    assert_eq!(got, None);
    assert!(took < Duration::from_millis(1500), "gave up at {took:?}");
}

#[test]
#[ignore = "timing: run with --release, see the header"]
fn layer_of_200_crossing_stars_tiles_fast() {
    let r = Rig::with_real_budget(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let stars: Vec<Feature> = (0..200)
        .map(|k| {
            star_at(
                999,
                499,
                18.0 + (k / 20) as f64 * 0.4,
                18.0 + (k % 20) as f64 * 0.4,
                0.15,
            )
        })
        .collect();
    for (k, chunk) in stars.chunks(40).enumerate() {
        r.part(&h, A, RING, k as u32, chunk.to_vec()).unwrap();
    }
    r.commit(&h, A, RING, 5).unwrap();
    for z in [5u8, 7] {
        let (l, took) = timed_tile(&r, 20.0, 20.0, z);
        assert!(l.is_some(), "z{z} is drawn");
        assert!(took < TILE_LIMIT, "z{z}: {took:?}");
    }
}

#[test]
#[ignore = "timing: run with --release, see the header"]
fn zone_with_a_detailed_coast_tiles_fast() {
    for (n, wave, amp) in [(5000, 0.01, 0.03), (5000, 0.5, 0.02)] {
        let r = Rig::with_real_budget(vec![plug(A)]);
        let h = r.up(&[A], &[(RING, "Ring")]);
        r.set_layer(&h, A, RING, vec![zone_coast(n, wave, amp)])
            .unwrap();
        for (lat, lon) in [(5.0, 5.0), (0.1, 0.2), (0.5, 8.0)] {
            let (l, took) = timed_tile(&r, lat, lon, 7);
            assert!(l.is_some(), "tile at {lat},{lon} is drawn");
            assert!(took < TILE_LIMIT, "tile at {lat},{lon}: {took:?}");
        }
    }
}
