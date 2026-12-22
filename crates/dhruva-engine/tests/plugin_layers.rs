// SPDX-License-Identifier: GPL-3.0-or-later
//! Plugin vector layers drawn by the engine (plan Task 14). A fake host plays
//! the plugin host; the plugin clock is a test clock, so the one-a-second
//! rule takes no real time.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_core::{ColourMode, LatLon as GeoLatLon, lonlat_to_world_px};
use dhruva_engine::plugins::{
    PluginCode, PluginEvent, PluginHooks, PluginLayerInfo, PluginState, PluginTime,
};
use dhruva_engine::{Engine, EngineEvent, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use dhruva_s52::drawlist::{DrawItem, DrawList};
use fake_host::{FakeHost, FakeLauncher};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(20);
const PPM: f32 = 96.0 / 25.4;

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::yield_now();
    }
}

struct FakeCode;

impl PluginCode for FakeCode {
    fn wasm(&self, id: &str) -> std::io::Result<Vec<u8>> {
        Ok(format!("wasm:{id}").into_bytes())
    }
}

fn plug(id: &str) -> InstalledPlugin {
    InstalledPlugin {
        id: id.to_string(),
        version: "1.0.0".into(),
        sha256: [1; 32],
        key: None,
        source: InstallSource::File,
        on: true,
        granted: vec![],
        revoked: vec![],
        memory_bytes: 128 << 20,
        storage_bytes: 64 << 20,
        licence: "MIT".into(),
        host: HostKind::Gpl,
        notices_muted: false,
    }
}

const A: &str = "org.a";
const B: &str = "org.b";
const C: &str = "org.c";
const RING: &str = "ring";

fn offers_layers(layers: &[(&str, &str)]) -> Offers {
    Offers {
        layers: layers
            .iter()
            .map(|(id, name)| LayerInfo {
                id: (*id).to_string(),
                name: (*name).to_string(),
            })
            .collect(),
        panels: vec![],
        commands: vec![],
        settings_schema: None,
        wants: vec![],
    }
}

fn is_load(m: &ToHost) -> bool {
    matches!(m, ToHost::Load { .. })
}

struct Rig {
    dir: TempDir,
    time: PluginTime,
    hosts: Receiver<FakeHost>,
    launcher: FakeLauncher,
    engine: Engine,
    next_req: Mutex<u64>,
}

impl Rig {
    fn new(plugins: Vec<InstalledPlugin>) -> Rig {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        {
            let store = PluginStore::open(&data).unwrap();
            for p in &plugins {
                store.upsert(p).unwrap();
            }
        }
        let clock = FakeClock::new();
        let time = PluginTime::test();
        let (launcher, hosts) = FakeLauncher::new();
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
        cfg.plugin_hooks = PluginHooks {
            time: Some(time.clone()),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            ..Default::default()
        };
        let engine = common::open(cfg);
        Rig {
            dir,
            time,
            hosts,
            launcher,
            engine,
            next_req: Mutex::new(1),
        }
    }

    fn data(&self) -> std::path::PathBuf {
        self.dir.path().join("data")
    }

    fn strikes(&self, id: &str) -> usize {
        PluginStore::open(&self.data()).unwrap().strikes(id).len()
    }

    fn advance_ms(&self, ms: u64) {
        self.time.advance(Duration::from_millis(ms));
        self.engine.plugins_barrier();
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    /// A host that has loaded each plugin, offering the layers.
    fn up(&self, ids: &[&str], layers: &[(&str, &str)]) -> FakeHost {
        let h = self.hosts.recv_timeout(WAIT).expect("a host was launched");
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers_layers(layers),
                compiled: None,
            });
        }
        for id in ids {
            wait_until(&format!("{id} running"), || {
                self.state(id) == Some(PluginState::Running)
            });
        }
        h
    }

    fn send(&self, h: &FakeHost, plugin: &str, request: Request) -> u64 {
        let n = {
            let mut g = self.next_req.lock().unwrap();
            *g += 1;
            *g
        };
        h.send(&FromHost::Request {
            plugin: PluginId(plugin.into()),
            req: ReqId(n),
            request,
        });
        n
    }

    fn reply(&self, h: &FakeHost, n: u64) -> Result<Reply, HostError> {
        let Some(ToHost::Reply { result, .. }) = h.wait_for(
            WAIT,
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
        ) else {
            panic!("no answer to {n}")
        };
        result
    }

    fn ask(&self, h: &FakeHost, plugin: &str, request: Request) -> Result<Reply, HostError> {
        let n = self.send(h, plugin, request);
        self.reply(h, n)
    }

    fn set_layer(
        &self,
        h: &FakeHost,
        plugin: &str,
        layer: &str,
        features: Vec<Feature>,
    ) -> Result<Reply, HostError> {
        self.ask(
            h,
            plugin,
            Request::SetLayer(LayerData {
                layer: layer.into(),
                features,
            }),
        )
    }

    fn part(
        &self,
        h: &FakeHost,
        plugin: &str,
        layer: &str,
        seq: u32,
        features: Vec<Feature>,
    ) -> Result<Reply, HostError> {
        self.ask(
            h,
            plugin,
            Request::LayerPart(LayerPart {
                layer: layer.into(),
                seq,
                features,
            }),
        )
    }

    fn commit(
        &self,
        h: &FakeHost,
        plugin: &str,
        layer: &str,
        parts: u32,
    ) -> Result<Reply, HostError> {
        self.ask(
            h,
            plugin,
            Request::LayerCommit {
                layer: layer.into(),
                parts,
            },
        )
    }

    fn layer(&self, plugin: &str, layer: &str) -> Option<PluginLayerInfo> {
        self.engine
            .plugin_layers()
            .into_iter()
            .find(|l| l.plugin == plugin && l.layer == layer)
    }

    fn features(&self, plugin: &str, layer: &str) -> Option<usize> {
        self.engine
            .plugin_layer_stats(plugin, layer)
            .map(|s| s.features)
    }

    fn tile(&self, plugin: &str, layer: &str, z: u8, x: u32, y: u32) -> Option<DrawList> {
        self.engine
            .plugin_layer_tile(plugin, layer, z, x, y, PPM)
            .expect("tile")
            .map(|b| DrawList::decode(&b).expect("a valid draw list"))
    }
}

fn pt(lat: f64, lon: f64) -> LatLon {
    LatLon {
        lat_deg: lat,
        lon_deg: lon,
    }
}

fn dot(lat: f64, lon: f64) -> Feature {
    Feature {
        id: None,
        details: None,
        role: ColourRole::Primary,
        geometry: Geometry::Point {
            at: pt(lat, lon),
            symbol: Symbol::Plugin(PluginSymbol::Dot),
            rotation_deg: 0.0,
            label: None,
        },
    }
}

fn labelled(lat: f64, lon: f64, label: &str) -> Feature {
    Feature {
        geometry: Geometry::Point {
            at: pt(lat, lon),
            symbol: Symbol::Plugin(PluginSymbol::Dot),
            rotation_deg: 0.0,
            label: Some(label.into()),
        },
        ..dot(lat, lon)
    }
}

fn line(points: Vec<LatLon>, width_mm: f32) -> Feature {
    Feature {
        id: None,
        details: None,
        role: ColourRole::Primary,
        geometry: Geometry::Polyline {
            points,
            width_mm,
            style: LineStyle::Solid,
            label: None,
        },
    }
}

fn area(lat: f64, lon: f64, half_deg: f64, fill_alpha: u8) -> Feature {
    Feature {
        id: None,
        details: None,
        role: ColourRole::Primary,
        geometry: Geometry::Polygon {
            points: vec![
                pt(lat - half_deg, lon - half_deg),
                pt(lat - half_deg, lon + half_deg),
                pt(lat + half_deg, lon + half_deg),
                pt(lat + half_deg, lon - half_deg),
            ],
            width_mm: 0.3,
            style: LineStyle::Solid,
            fill_alpha,
        },
    }
}

/// The tile at `z` that holds a position, and the pixel in it.
fn tile_at(lat: f64, lon: f64, z: u8) -> (u32, u32, f64, f64) {
    let (wx, wy) = lonlat_to_world_px(GeoLatLon { lat, lon }, z);
    let (x, y) = ((wx / 256.0).floor() as u32, (wy / 256.0).floor() as u32);
    (x, y, wx - f64::from(x) * 256.0, wy - f64::from(y) * 256.0)
}

fn triangles(l: &DrawList) -> Vec<(u16, u8)> {
    l.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Triangles { colour, alpha, .. } => Some((*colour, *alpha)),
            _ => None,
        })
        .collect()
}

fn lines(l: &DrawList) -> Vec<&Vec<[f32; 2]>> {
    l.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Line { points, .. } => Some(points),
            _ => None,
        })
        .collect()
}

fn texts(l: &DrawList) -> Vec<String> {
    l.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn changed(rx: &Receiver<EngineEvent>) -> usize {
    rx.try_iter()
        .filter(|e| matches!(e, EngineEvent::Plugins(PluginEvent::LayerChanged { .. })))
        .count()
}

// ---------------------------------------------------------------- tiles

#[test]
fn layer_tiles_contain_features_in_that_tile_only() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let z = 6;
    r.set_layer(&h, A, RING, vec![dot(10.0, 10.0), dot(-40.0, 100.0)])
        .unwrap();
    assert_eq!(r.features(A, RING), Some(2));
    let (ax, ay, _, _) = tile_at(10.0, 10.0, z);
    let (bx, by, _, _) = tile_at(-40.0, 100.0, z);
    let a = r
        .tile(A, RING, z, ax, ay)
        .expect("a tile with the first dot");
    let b = r
        .tile(A, RING, z, bx, by)
        .expect("a tile with the second dot");
    // One dot each: a filled shape of triangles.
    assert_eq!(triangles(&a).len(), 1, "{a:?}");
    assert_eq!(triangles(&b).len(), 1);
    // The colour id is the role's place in the palette: primary is 0.
    assert_eq!(triangles(&a)[0].0, 0);
    // A tile with nothing in it has no list.
    assert!(r.tile(A, RING, z, 0, 0).is_none());
    // A layer that is not there has none either.
    assert!(r.tile(A, "other", z, ax, ay).is_none());
    assert!(r.tile("org.nobody", RING, z, ax, ay).is_none());
    // A tile off the world is an error, not a panic.
    assert!(r.engine.plugin_layer_tile(A, RING, 3, 99, 0, PPM).is_err());
}

#[test]
fn area_alpha_capped_day_and_night() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(
        &h,
        A,
        RING,
        vec![area(20.0, 20.0, 0.5, 255), area(30.0, 30.0, 0.5, 100)],
    )
    .unwrap();
    let alphas = |mode: ColourModeKind, z: u8, lat: f64, lon: f64| {
        r.engine.plugin_set_colour_mode(mode);
        let (x, y, _, _) = tile_at(lat, lon, z);
        let l = r.tile(A, RING, z, x, y).expect("a tile");
        triangles(&l).into_iter().map(|t| t.1).collect::<Vec<_>>()
    };
    // Opaque asked for: Day and Dusk give 50%, Night 35%.
    assert_eq!(alphas(ColourModeKind::Day, 5, 20.0, 20.0), vec![128]);
    assert_eq!(alphas(ColourModeKind::Dusk, 5, 20.0, 20.0), vec![128]);
    assert_eq!(alphas(ColourModeKind::Night, 5, 20.0, 20.0), vec![89]);
    // Less than the cap is kept as asked.
    assert_eq!(alphas(ColourModeKind::Day, 5, 30.0, 30.0), vec![100]);
    assert_eq!(alphas(ColourModeKind::Night, 5, 30.0, 30.0), vec![89]);
}

#[test]
fn user_opacity_applied() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![area(20.0, 20.0, 0.5, 255)])
        .unwrap();
    r.engine.plugin_set_colour_mode(ColourModeKind::Day);
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let alpha = |r: &Rig| triangles(&r.tile(A, RING, 5, x, y).unwrap())[0].1;
    assert_eq!(alpha(&r), 128);
    r.engine.set_plugin_layer(A, RING, true, 0.5).unwrap();
    assert_eq!(alpha(&r), 64);
    r.engine.set_plugin_layer(A, RING, true, 0.1).unwrap();
    assert_eq!(alpha(&r), 13);
    let info = r.layer(A, RING).unwrap();
    assert!(info.on && (info.opacity - 0.1).abs() < 1e-6);
    // Off: nothing is drawn. Out of range or unknown is an error.
    r.engine.set_plugin_layer(A, RING, false, 0.5).unwrap();
    assert!(r.tile(A, RING, 5, x, y).is_none());
    assert!(!r.layer(A, RING).unwrap().on);
    for bad in [0.05, 1.5, f32::NAN] {
        assert!(r.engine.set_plugin_layer(A, RING, true, bad).is_err());
    }
    assert!(r.engine.set_plugin_layer(A, "nope", true, 1.0).is_err());
    // The choice is kept by the engine.
    let store = PluginStore::open(&r.data()).unwrap();
    assert!(!store.layer_pref(A, RING).on);
}

#[test]
fn night_palette_has_no_white_or_blue() {
    let r = Rig::new(vec![]);
    let night = r.engine.plugin_palette(ColourMode::Night);
    assert_eq!(night.len(), 16 * 4, "sixteen roles, RGBA");
    for (i, c) in night.chunks(4).enumerate() {
        assert!(c[0] <= 230, "role {i}: red {} is too bright", c[0]);
        assert!(c[1] <= c[0] / 4 && c[2] <= c[0] / 4, "role {i}: {c:?}");
        assert_eq!(c[3], 255);
    }
    let day = r.engine.plugin_palette(ColourMode::Day);
    let dusk = r.engine.plugin_palette(ColourMode::Dusk);
    assert_eq!(day.len(), 64);
    assert_eq!(dusk.len(), 64);
    assert_ne!(day, night);
    // Primary is the app's accent in Day.
    assert_eq!(&day[0..3], &[0x0B, 0x3D, 0x91]);
}

#[test]
fn layer_update_never_touches_chart_cache() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // A chart tile in the chart's own cache.
    let before = r.engine.vector_tile(2, 1, 1, PPM).unwrap();
    let cached = r.engine.cached_vector_tiles();
    assert!(cached >= 1, "the chart tile is cached");
    let (x, y, _, _) = tile_at(10.0, 10.0, 4);
    for i in 0..100u32 {
        r.set_layer(&h, A, RING, vec![dot(10.0 + f64::from(i) * 1e-4, 10.0)])
            .unwrap();
        r.advance_ms(1000);
        // Each version is drawn, which fills the plugin cache, not the
        // chart's.
        assert!(r.tile(A, RING, 4, x, y).is_some());
        assert_eq!(r.engine.cached_vector_tiles(), cached, "update {i}");
    }
    let after = r.engine.vector_tile(2, 1, 1, PPM).unwrap();
    assert_eq!(before, after);
    assert_eq!(r.engine.cached_vector_tiles(), cached);
}

#[test]
fn layer_updates_limited_to_one_per_second() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let rx = r.engine.subscribe();
    let n = |k: usize| (0..k).map(|i| dot(1.0 + i as f64, 1.0)).collect::<Vec<_>>();
    // The first goes at once; the next two come inside the second and are
    // held, and every one is answered "done".
    assert_eq!(r.set_layer(&h, A, RING, n(1)), Ok(Reply::Done));
    assert_eq!(r.features(A, RING), Some(1));
    assert_eq!(r.set_layer(&h, A, RING, n(2)), Ok(Reply::Done));
    assert_eq!(r.set_layer(&h, A, RING, n(3)), Ok(Reply::Done));
    r.advance_ms(999);
    assert_eq!(r.features(A, RING), Some(1), "still the first");
    assert_eq!(changed(&rx), 1);
    // A second after the first, the latest is applied, with no other
    // message to wake anything.
    r.advance_ms(1);
    wait_until("the held layer applies", || r.features(A, RING) == Some(3));
    assert_eq!(changed(&rx), 1, "one change for the two held updates");
    // Nothing held: the next goes at once.
    r.advance_ms(1000);
    assert_eq!(r.set_layer(&h, A, RING, n(4)), Ok(Reply::Done));
    assert_eq!(r.features(A, RING), Some(4));
    // A removal is not held.
    assert_eq!(
        r.ask(&h, A, Request::RemoveLayer(RING.into())),
        Ok(Reply::Done)
    );
    assert_eq!(r.features(A, RING), None);
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn headless_tile_includes_plugin_layer() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let z = 5;
    let (x, y, px, py) = tile_at(20.0, 20.5, z);
    let base_vectors = r
        .engine
        .render_tile_with_vectors(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    // A wide line along 20 N from 20 E to 21 E: its middle is under (px, py).
    r.set_layer(
        &h,
        A,
        RING,
        vec![line(vec![pt(20.0, 20.0), pt(20.0, 21.0)], 3.0)],
    )
    .unwrap();
    let with = r
        .engine
        .render_tile_with_plugin_layers(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    let canvas = tiny_skia::Pixmap::decode_png(&with).unwrap();
    let c = canvas.pixel(px as u32, py as u32).unwrap();
    assert_eq!(
        [c.red(), c.green(), c.blue(), c.alpha()],
        [0x0B, 0x3D, 0x91, 255],
        "the primary colour of Day under the line"
    );
    // The chart's own path does not know about the layer.
    let again = r
        .engine
        .render_tile_with_vectors(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    assert_eq!(again, base_vectors);
    assert_ne!(with, base_vectors);
    // Night: the same place is red on black, not the Day colour.
    let night = r
        .engine
        .render_tile_with_plugin_layers(z, x, y, ColourMode::Night, PPM)
        .unwrap();
    let n = tiny_skia::Pixmap::decode_png(&night)
        .unwrap()
        .pixel(px as u32, py as u32)
        .unwrap();
    assert_eq!([n.red(), n.green(), n.blue()], [176, 0, 0]);
    // A layer switched off is not drawn.
    r.engine.set_plugin_layer(A, RING, false, 1.0).unwrap();
    let off = r
        .engine
        .render_tile_with_plugin_layers(z, x, y, ColourMode::Day, PPM)
        .unwrap();
    assert_eq!(off, base_vectors);
}

#[test]
fn stopped_plugin_layer_kept_and_marked() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![dot(10.0, 10.0)]).unwrap();
    r.set_layer(&h, B, RING, vec![dot(10.0, 10.0)]).unwrap();
    assert!(!r.layer(A, RING).unwrap().stopped);
    // A fault stops A: its layer stays, marked.
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "boom".into(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    let a = r.layer(A, RING).expect("still listed");
    assert!(a.stopped);
    assert_eq!(a.name, "Ring");
    assert_eq!(r.features(A, RING), Some(1));
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    assert!(r.tile(A, RING, 6, x, y).is_some(), "still drawn");
    assert!(!r.layer(B, RING).unwrap().stopped);
}

#[test]
fn turned_off_plugin_layer_removed() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![dot(10.0, 10.0)]).unwrap();
    r.set_layer(&h, B, RING, vec![dot(10.0, 10.0)]).unwrap();
    let rx = r.engine.subscribe();
    r.engine.plugin_set_on(A, false).unwrap();
    r.engine.plugins_barrier();
    assert_eq!(r.state(A), Some(PluginState::Off));
    assert!(r.layer(A, RING).is_none());
    assert_eq!(r.features(A, RING), None);
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    assert!(r.tile(A, RING, 6, x, y).is_none());
    assert!(changed(&rx) >= 1, "the app is told the layer is gone");
    // B is not touched.
    assert!(r.layer(B, RING).is_some());
    assert!(r.tile(B, RING, 6, x, y).is_some());
    // Removing a plugin drops its layers too.
    r.engine.plugin_remove(B).unwrap();
    r.engine.plugins_barrier();
    assert!(r.layer(B, RING).is_none());
}

#[test]
fn tile_over_budget_returns_none() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(
        &h,
        A,
        RING,
        (0..2000)
            .map(|i| dot(10.0, 10.0 + f64::from(i) * 1e-4))
            .collect(),
    )
    .unwrap();
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    // A real budget, spent inside the tile: 2,000 features at 0.5 ms.
    r.engine.plugin_set_tile_budget_ms(100);
    r.engine.plugin_set_tile_feature_delay_us(500);
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    assert_eq!(
        r.engine.plugin_layer_tile(A, RING, 6, x, y, PPM).unwrap(),
        None,
        "over budget is no list, not an error"
    );
    // The answer is not kept: with time to spare, the same tile is drawn.
    r.engine.plugin_set_tile_feature_delay_us(0);
    r.engine.plugin_set_tile_budget_ms(500);
    assert!(r.tile(A, RING, 6, x, y).is_some());
    // The engine and the plugin go on as before.
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.state(A), Some(PluginState::Running));
}

// ------------------------------------------------------- hostile content

#[test]
fn bad_feature_dropped_and_counted() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let bad_line = |p: LatLon| line(vec![pt(1.0, 1.0), p], 0.3);
    let features = vec![
        dot(10.0, 10.0),
        dot(11.0, 11.0),
        dot(12.0, 12.0),
        line(vec![pt(1.0, 1.0), pt(2.0, 2.0)], 0.3),
        // Bad: NaN, infinity, off the globe, empty, one point, NaN width.
        dot(f64::NAN, 5.0),
        bad_line(pt(f64::INFINITY, 0.0)),
        bad_line(pt(0.0, 181.0)),
        line(vec![], 0.3),
    ];
    assert_eq!(r.set_layer(&h, A, RING, features), Ok(Reply::Done));
    let s = r.engine.plugin_layer_stats(A, RING).unwrap();
    assert_eq!((s.features, s.dropped), (4, 4));
    // Neither the host nor the plugin is punished.
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
    // The good ones are drawn.
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    assert!(r.tile(A, RING, 6, x, y).is_some());
    // Most of a layer bad: refused without a strike, the old one stays.
    r.advance_ms(1000);
    let mostly_bad = vec![
        dot(1.0, 1.0),
        dot(f64::NAN, 1.0),
        dot(f64::NAN, 2.0),
        dot(91.0, 2.0),
    ];
    assert!(matches!(
        r.set_layer(&h, A, RING, mostly_bad),
        Err(HostError::InvalidInput(_))
    ));
    assert_eq!(r.strikes(A), 0);
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(4), "the old layer stays");
    assert_eq!(r.launcher.kills(), 0);
    // A width of NaN, or a rotation of infinity, is a bad feature too.
    let mut f = line(vec![pt(1.0, 1.0), pt(2.0, 2.0)], f32::NAN);
    let g = Feature {
        geometry: Geometry::Point {
            at: pt(1.0, 1.0),
            symbol: Symbol::S52(5),
            rotation_deg: f32::INFINITY,
            label: None,
        },
        ..dot(1.0, 1.0)
    };
    f.id = Some("w".into());
    r.set_layer(&h, A, RING, vec![dot(5.0, 5.0), dot(6.0, 6.0), f, g])
        .unwrap();
    let s = r.engine.plugin_layer_stats(A, RING).unwrap();
    assert_eq!((s.features, s.dropped), (2, 2));
}

#[test]
fn polar_and_extreme_coordinates_never_panic() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(
        &h,
        A,
        RING,
        vec![
            dot(90.0, 0.0),
            dot(-90.0, 180.0),
            line(vec![pt(89.9, -180.0), pt(-89.9, 180.0)], 1.0),
            area(89.0, 0.0, 1.0, 255),
            Feature {
                geometry: Geometry::Polygon {
                    points: vec![
                        pt(90.0, -180.0),
                        pt(90.0, 180.0),
                        pt(-90.0, 180.0),
                        pt(-90.0, -180.0),
                    ],
                    width_mm: 0.3,
                    style: LineStyle::Dash,
                    fill_alpha: 255,
                },
                ..dot(0.0, 0.0)
            },
        ],
    )
    .unwrap();
    for z in [0u8, 1, 2, 8, 12, 18, 22] {
        for (x, y) in [
            (0u32, 0u32),
            ((1 << z) - 1, 0),
            (0, (1 << z) - 1),
            ((1 << z) - 1, (1 << z) - 1),
        ] {
            let _ = r.engine.plugin_layer_tile(A, RING, z, x, y, PPM).unwrap();
        }
    }
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
fn antimeridian_polyline_tiles_on_both_sides() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // From 179 E to 179 W: a short line over the date line, not one
    // across the whole world.
    r.set_layer(
        &h,
        A,
        RING,
        vec![line(vec![pt(0.0, 179.0), pt(0.0, -179.0)], 1.0)],
    )
    .unwrap();
    let z = 3;
    let east = r
        .tile(A, RING, z, 7, 3)
        .or_else(|| r.tile(A, RING, z, 7, 4));
    let west = r
        .tile(A, RING, z, 0, 3)
        .or_else(|| r.tile(A, RING, z, 0, 4));
    let (east, west) = (east.expect("the east end"), west.expect("the west end"));
    for (name, l) in [("east", &east), ("west", &west)] {
        let ls = lines(l);
        assert_eq!(ls.len(), 1, "{name}: one piece");
        // About 2 degrees of 360 is 0.6% of 2048 px: a few pixels, which
        // is under 100 units a tile, not thousands.
        let xs = ls[0].iter().map(|p| p[0]);
        let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        assert!(hi - lo < 600.0, "{name}: {lo}..{hi}");
    }
    // The tiles in between have nothing.
    for x in 1..7 {
        assert!(r.tile(A, RING, z, x, 3).is_none(), "tile {x}");
        assert!(r.tile(A, RING, z, x, 4).is_none(), "tile {x}");
    }
    // An area across the date line is filled on both sides too.
    r.advance_ms(1000);
    r.set_layer(
        &h,
        A,
        RING,
        vec![Feature {
            geometry: Geometry::Polygon {
                points: vec![
                    pt(-2.0, 178.0),
                    pt(-2.0, -178.0),
                    pt(2.0, -178.0),
                    pt(2.0, 178.0),
                ],
                width_mm: 0.3,
                style: LineStyle::Solid,
                fill_alpha: 100,
            },
            ..dot(0.0, 0.0)
        }],
    )
    .unwrap();
    let both = |x: u32| {
        [3u32, 4]
            .iter()
            .filter_map(|y| r.tile(A, RING, z, x, *y))
            .any(|l| !triangles(&l).is_empty())
    };
    assert!(both(7) && both(0));
    assert!(!both(3));
}

#[test]
fn labels_and_names_are_plain_text() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Wind\u{0}\u{202E}\nmap")]);
    let name = r.layer(A, RING).unwrap().name;
    assert!(
        !name.chars().any(|c| c.is_control() || c == '\u{202E}'),
        "{name:?}"
    );
    let long = format!("a\u{202E}b\n{}", "x".repeat(300));
    r.set_layer(&h, A, RING, vec![labelled(10.0, 10.0, &long)])
        .unwrap();
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    let l = r.tile(A, RING, 6, x, y).unwrap();
    let t = texts(&l);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].chars().count(), 100);
    assert!(t[0].starts_with("a b "), "{:?}", t[0]);
    assert!(!t[0].chars().any(|c| c.is_control() || c == '\u{202E}'));
}

// ------------------------------------------------------------ caps, parts

/// 20,000 dots a part: well inside a message, so a host could send them.
fn dots(n: usize, seed: f64) -> Vec<Feature> {
    (0..n)
        .map(|i| {
            dot(
                10.0 + (i % 1000) as f64 * 1e-3,
                seed + (i / 1000) as f64 * 1e-3,
            )
        })
        .collect()
}

#[test]
fn huge_layer_is_refused_and_struck() {
    // The `bad/huge-layer` plugin publishes 300,000 point features. The host
    // refuses that before it is sent (host tests: `over_cap_layer_is_refused_in_the_host`);
    // a host that sends the same layer in parts is refused by the engine at
    // the part that goes over 200,000, and the plugin is struck.
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![dot(1.0, 1.0)]).unwrap();
    let mut refused = None;
    for seq in 0..15u32 {
        match r.part(&h, A, RING, seq, dots(20_000, f64::from(seq))) {
            Ok(_) => {}
            Err(e) => {
                refused = Some((seq, e));
                break;
            }
        }
    }
    let (seq, e) = refused.expect("refused");
    assert_eq!(seq, 10, "at the part that goes past 200,000 features");
    assert_eq!(e, HostError::TooLarge);
    assert_eq!(r.strikes(A), 1);
    assert_eq!(r.launcher.kills(), 0, "the host is not blamed");
    // What was staged is gone, and so is any hope of a commit.
    assert!(r.commit(&h, A, RING, 10).is_err());
    assert!(r.engine.plugin_layer_bytes() > 0, "the old layer is held");
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(1), "the old layer stays");
}

#[test]
fn over_cap_layer_is_refused_and_old_one_kept() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![dot(1.0, 1.0), dot(2.0, 2.0)])
        .unwrap();
    let old_bytes = r.engine.plugin_layer_bytes();
    // 33 parts of about 1 MiB of long polylines go past 32 MiB encoded.
    let long = || {
        line(
            (0..10_000)
                .map(|i| pt(f64::from(i % 80), f64::from(i % 170)))
                .collect(),
            0.3,
        )
    };
    let per_part = 6; // 6 x 160 KB, under the part cap
    let mut refused = None;
    for seq in 0..40u32 {
        match r.part(&h, A, RING, seq, (0..per_part).map(|_| long()).collect()) {
            Ok(_) => {}
            Err(e) => {
                refused = Some((seq, e));
                break;
            }
        }
    }
    let (seq, e) = refused.expect("refused before 40 parts");
    assert!((30..=36).contains(&seq), "refused at part {seq}");
    assert_eq!(e, HostError::TooLarge);
    assert_eq!(r.strikes(A), 1);
    // The staged parts were freed; the old layer is untouched.
    assert_eq!(r.engine.plugin_layer_bytes(), old_bytes);
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(2));
}

#[test]
fn layer_parts_apply_only_at_commit() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let rx = r.engine.subscribe();
    r.set_layer(&h, A, RING, vec![dot(1.0, 1.0)]).unwrap();
    r.advance_ms(1000);
    let _ = changed(&rx);
    assert_eq!(r.part(&h, A, RING, 0, dots(10, 0.0)), Ok(Reply::Done));
    assert_eq!(r.part(&h, A, RING, 1, dots(5, 1.0)), Ok(Reply::Done));
    // Staged data counts against the engine's plugin data.
    assert!(r.engine.plugin_layer_bytes() > 0);
    // Nothing shows until the commit: the old layer is the one served.
    assert_eq!(r.features(A, RING), Some(1));
    assert_eq!(changed(&rx), 0);
    assert_eq!(r.commit(&h, A, RING, 2), Ok(Reply::Done));
    assert_eq!(r.features(A, RING), Some(15));
    assert_eq!(changed(&rx), 1);
    // Staging is gone: a second commit has nothing to commit.
    assert!(r.commit(&h, A, RING, 2).is_err());
    // Starting again at part 0 drops what was half sent.
    r.advance_ms(1000);
    r.part(&h, A, RING, 0, dots(7, 0.0)).unwrap();
    r.part(&h, A, RING, 1, dots(7, 1.0)).unwrap();
    r.part(&h, A, RING, 0, dots(3, 2.0)).unwrap();
    r.commit(&h, A, RING, 1).unwrap();
    assert_eq!(r.features(A, RING), Some(3));
    // The wrong number of parts, a gap, or a layer that was not offered:
    // refused, nothing applied, no strike.
    r.advance_ms(1000);
    r.part(&h, A, RING, 0, dots(4, 0.0)).unwrap();
    assert!(matches!(
        r.part(&h, A, RING, 2, dots(4, 0.0)),
        Err(HostError::InvalidInput(_))
    ));
    assert!(
        r.commit(&h, A, RING, 1).is_err(),
        "the gap dropped the staging"
    );
    r.part(&h, A, RING, 0, dots(4, 0.0)).unwrap();
    assert!(matches!(
        r.commit(&h, A, RING, 2),
        Err(HostError::InvalidInput(_))
    ));
    assert!(matches!(
        r.part(&h, A, "other", 0, dots(1, 0.0)),
        Err(HostError::InvalidInput(_))
    ));
    r.advance_ms(1000);
    assert_eq!(r.features(A, RING), Some(3));
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn half_sent_layer_is_dropped_if_the_plugin_stops() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.part(&h, A, RING, 0, dots(100, 0.0)).unwrap();
    assert!(r.engine.plugin_layer_bytes() > 0);
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: String::new(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    r.engine.plugins_barrier();
    assert_eq!(r.engine.plugin_layer_bytes(), 0, "the half layer is gone");
    assert_eq!(r.features(A, RING), None);
}

#[test]
fn parts_sent_during_init_are_staged_and_the_commit_waits_for_loaded() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.hosts.recv_timeout(WAIT).expect("a host");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .unwrap();
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    // Far more than the 4 MiB a plugin may have held while loading.
    for seq in 0..8u32 {
        assert_eq!(
            r.part(&h, A, RING, seq, dots(20_000, f64::from(seq))),
            Ok(Reply::Done)
        );
    }
    assert_eq!(
        r.commit(&h, A, RING, 8),
        Ok(Reply::Done),
        "an answer at once"
    );
    assert_eq!(r.features(A, RING), None, "not shown before Loaded");
    h.send(&FromHost::Loaded {
        plugin,
        offers: offers_layers(&[(RING, "Ring")]),
        compiled: None,
    });
    wait_until("running", || r.state(A) == Some(PluginState::Running));
    wait_until("applied", || r.features(A, RING) == Some(160_000));
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn parts_of_a_layer_never_offered_are_dropped_at_loaded() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.hosts.recv_timeout(WAIT).expect("a host");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .unwrap();
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    r.part(&h, A, "ghost", 0, dots(1000, 0.0)).unwrap();
    r.commit(&h, A, "ghost", 1).unwrap();
    h.send(&FromHost::Loaded {
        plugin,
        offers: offers_layers(&[(RING, "Ring")]),
        compiled: None,
    });
    wait_until("running", || r.state(A) == Some(PluginState::Running));
    r.engine.plugins_barrier();
    assert_eq!(r.engine.plugin_layer_bytes(), 0);
    assert!(r.layer(A, "ghost").is_none());
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn data_cap_of_all_plugins_refuses_without_a_strike() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, dots(1000, 0.0)).unwrap();
    let held = r.engine.plugin_layer_bytes();
    assert!(held > 0);
    // Room for what A holds and a little more, but not for B's layer too.
    r.engine.plugin_set_data_cap(held + held / 4);
    let e = r.set_layer(&h, B, RING, dots(1000, 0.0)).unwrap_err();
    assert!(matches!(e, HostError::Unavailable(_)), "{e:?}");
    assert_eq!(r.strikes(B), 0, "it is not B's fault alone");
    assert_eq!(r.features(B, RING), None);
    // A replacing its own layer with a smaller one still works.
    r.advance_ms(1000);
    r.set_layer(&h, A, RING, dots(100, 0.0)).unwrap();
    assert_eq!(r.features(A, RING), Some(100));
    // And B fits now.
    r.engine.plugin_set_data_cap(held * 2);
    r.set_layer(&h, B, RING, dots(500, 0.0)).unwrap();
    assert_eq!(r.features(B, RING), Some(500));
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn layer_the_plugin_did_not_offer_is_an_error_only() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    assert!(matches!(
        r.set_layer(&h, A, "other", vec![dot(1.0, 1.0)]),
        Err(HostError::InvalidInput(_))
    ));
    assert!(matches!(
        r.ask(&h, A, Request::RemoveLayer("other".into())),
        Err(HostError::InvalidInput(_))
    ));
    assert_eq!(r.strikes(A), 0);
}

// ------------------------------------------------------------ fix round 1

/// A star polygon {n/m}: every point joins the one m steps on, so the
/// ring crosses itself about n x m times.
fn star(n: usize, m: usize, lat: f64, lon: f64, r: f64) -> Feature {
    let points = (0..n)
        .map(|k| {
            let a = std::f64::consts::TAU * ((k * m) % n) as f64 / n as f64;
            pt(lat + r * a.sin(), lon + r * a.cos())
        })
        .collect();
    Feature {
        geometry: Geometry::Polygon {
            points,
            width_mm: 0.3,
            style: LineStyle::Solid,
            fill_alpha: 255,
        },
        ..dot(lat, lon)
    }
}

#[test]
fn self_crossing_star_tile_stays_in_budget() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![star(10_000, 4999, 20.0, 20.0, 2.0)])
        .unwrap();
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let start = Instant::now();
    let l = r.tile(A, RING, 5, x, y).expect("the outline is drawn");
    // The bound: 10 s, twenty times the 500 ms budget. With the fix a tile
    // is ms of clipping and simplifying even in a debug build; without it
    // lyon runs for minutes and the call gives up after budget + 2 s, so
    // 10 s can only be met by not filling.
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
    assert!(
        triangles(&l).is_empty(),
        "too complex to fill: outline only"
    );
    assert!(!lines(&l).is_empty());
    assert!(r.engine.plugin_layer_fills_skipped() >= 1, "counted");
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
fn a_thousand_vertex_star_is_filled_or_skipped_in_time() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![star(1000, 499, 20.0, 20.0, 2.0)])
        .unwrap();
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let start = Instant::now();
    let _ = r.engine.plugin_layer_tile(A, RING, 5, x, y, PPM).unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn tile_output_is_capped() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // 400 zig-zag lines of 1,000 points, all inside one tile: over 3 MB of
    // list, though the layer itself is well under the cap.
    let zig = |k: usize| {
        let pts = (0..1000)
            .map(|i| {
                pt(
                    8.0 + (k % 10) as f64 * 0.1 + (i % 2) as f64 * 0.05,
                    8.0 + i as f64 * 0.005,
                )
            })
            .collect();
        line(pts, 0.3)
    };
    let big: Vec<_> = (0..400).map(zig).collect();
    for (k, chunk) in big.chunks(40).enumerate() {
        r.part(&h, A, RING, k as u32, chunk.to_vec()).unwrap();
    }
    r.commit(&h, A, RING, 10).unwrap();
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    let (x, y, _, _) = tile_at(10.0, 10.0, 4);
    assert_eq!(
        r.engine.plugin_layer_tile(A, RING, 4, x, y, PPM).unwrap(),
        None
    );
    assert!(
        sink.lock().unwrap().iter().any(|l| l.contains("too large")),
        "{:?}",
        sink.lock().unwrap()
    );
    // A layer with few features in the same place still draws.
    r.advance_ms(1000);
    r.set_layer(&h, A, RING, dots(100, 10.0)).unwrap();
    assert!(r.tile(A, RING, 4, x, y).is_some());
}

#[test]
fn slow_tile_stops_at_the_budget_inside_the_feature_loop() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, dots(3000, 10.0)).unwrap();
    // 3,000 features at 1 ms is 3 s of work; the budget is 100 ms.
    r.engine.plugin_set_tile_feature_delay_us(1000);
    r.engine.plugin_set_tile_budget_ms(100);
    let (x, y, _, _) = tile_at(10.0, 10.0, 6);
    let start = Instant::now();
    assert_eq!(
        r.engine.plugin_layer_tile(A, RING, 6, x, y, PPM).unwrap(),
        None
    );
    assert!(
        start.elapsed() < Duration::from_millis(1500),
        "gave up at {:?}, not after all the work",
        start.elapsed()
    );
    r.engine.plugin_set_tile_feature_delay_us(0);
    r.engine.plugin_set_tile_budget_ms(500);
    assert!(r.tile(A, RING, 6, x, y).is_some());
}

#[test]
fn the_index_is_counted_in_the_layer_and_the_cap() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // Two points 8 x 8 degrees apart: about 50 zoom-8 buckets each.
    let wide = |i: usize| line(vec![pt(0.0, i as f64 * 1e-6), pt(8.0, 10.0)], 0.3);
    let n = 1000;
    let feats = || (0..n).map(wide).collect::<Vec<_>>();
    r.set_layer(&h, A, RING, feats()).unwrap();
    let bytes = r.engine.plugin_layer_stats(A, RING).unwrap().bytes;
    // Each feature is about 150 bytes without its index, and at least 40
    // index entries of 8 bytes more with it.
    assert!(bytes >= n * 450, "{bytes} bytes for {n} lines");
    // A cap that fits the features alone refuses the layer.
    r.advance_ms(1000);
    r.engine.plugin_set_data_cap(bytes - bytes / 3);
    assert!(matches!(
        r.set_layer(&h, A, RING, feats()),
        Err(HostError::Unavailable(_))
    ));
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn set_layer_and_a_parted_layer_during_init_both_apply() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.hosts.recv_timeout(WAIT).expect("a host");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .unwrap();
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    r.set_layer(&h, A, "small", vec![dot(1.0, 1.0), dot(2.0, 2.0)])
        .unwrap();
    for seq in 0..3u32 {
        r.part(&h, A, "big", seq, dots(10, f64::from(seq))).unwrap();
    }
    r.commit(&h, A, "big", 3).unwrap();
    // The same layer set small, then in parts: the later one wins.
    r.set_layer(&h, A, "both", vec![dot(1.0, 1.0)]).unwrap();
    r.part(&h, A, "both", 0, dots(7, 0.0)).unwrap();
    r.part(&h, A, "both", 1, dots(7, 1.0)).unwrap();
    r.commit(&h, A, "both", 2).unwrap();
    // Two parted layers in a row on one name: each commit takes its own.
    r.part(&h, A, "twice", 0, dots(4, 0.0)).unwrap();
    r.commit(&h, A, "twice", 1).unwrap();
    r.part(&h, A, "twice", 0, dots(9, 0.0)).unwrap();
    r.commit(&h, A, "twice", 1).unwrap();
    h.send(&FromHost::Loaded {
        plugin,
        offers: offers_layers(&[("small", "S"), ("big", "B"), ("both", "C"), ("twice", "T")]),
        compiled: None,
    });
    wait_until("running", || r.state(A) == Some(PluginState::Running));
    wait_until("small", || r.features(A, "small") == Some(2));
    wait_until("big", || r.features(A, "big") == Some(30));
    r.advance_ms(1000);
    wait_until("both", || r.features(A, "both") == Some(14));
    r.advance_ms(1000);
    wait_until("twice", || r.features(A, "twice") == Some(9));
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn struck_off_and_master_off_remove_layers_but_a_fault_keeps_them() {
    let r = Rig::new(vec![plug(A), plug(B), plug(C)]);
    let h = r.up(&[A, B, C], &[(RING, "Ring")]);
    for p in [A, B, C] {
        r.set_layer(&h, p, RING, vec![dot(10.0, 10.0)]).unwrap();
    }
    // B stops with a fault: its layer stays, marked.
    h.send(&FromHost::Fault {
        plugin: PluginId(B.into()),
        kind: FaultKind::Trap,
        text: String::new(),
    });
    wait_until("B stopped", || {
        matches!(r.state(B), Some(PluginState::Stopped { .. }))
    });
    assert!(r.layer(B, RING).unwrap().stopped);
    // A is struck off: three layers over the cap in ten minutes.
    for _ in 0..3 {
        for seq in 0..11u32 {
            let _ = r.part(&h, A, RING, seq, dots(20_000, 0.0));
        }
    }
    wait_until("A struck off", || {
        matches!(r.state(A), Some(PluginState::TurnedOff { .. }))
    });
    assert!(
        r.layer(A, RING).is_none(),
        "a turned-off plugin has no layers"
    );
    assert_eq!(r.features(A, RING), None);
    // The master switch off: nothing of any plugin is drawn.
    r.engine.plugins_set_master(false);
    r.engine.plugins_barrier();
    assert!(
        r.engine.plugin_layers().is_empty(),
        "{:?}",
        r.engine.plugin_layers()
    );
    assert_eq!(r.engine.plugin_layer_bytes(), 0);
}

// ------------------------------------------------------------ fix round 2

/// A star polygon at a given place; `r` is its radius in degrees.
fn star_at(n: usize, m: usize, lat: f64, lon: f64, r: f64) -> Feature {
    star(n, m, lat, lon, r)
}

#[test]
fn self_crossing_999_star_fill_stays_in_budget() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // {999/499}: about 500,000 crossings, and every step is a long chord,
    // so the half-pixel simplify keeps all 999 vertices.
    r.set_layer(&h, A, RING, vec![star_at(999, 499, 20.0, 20.0, 2.0)])
        .unwrap();
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let start = Instant::now();
    let l = r.tile(A, RING, 5, x, y).expect("the outline is drawn");
    // The bound: 1.5 s, the 500 ms budget and 1 s for a debug build. A
    // fill of this star takes lyon seconds (tens in debug); the call gives
    // up after the budget plus 2 s, and then there is no tile at all.
    assert!(
        start.elapsed() < Duration::from_millis(1500),
        "{:?}",
        start.elapsed()
    );
    assert!(triangles(&l).is_empty(), "too many crossings to fill");
    assert!(!lines(&l).is_empty());
    assert!(r.engine.plugin_layer_fills_skipped() >= 1);
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
fn a_layer_of_200_crossing_stars_tiles_within_the_budget() {
    let r = Rig::new(vec![plug(A)]);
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
        let (x, y, _, _) = tile_at(20.0, 20.0, z);
        let start = Instant::now();
        let l = r.engine.plugin_layer_tile(A, RING, z, x, y, PPM).unwrap();
        assert!(
            start.elapsed() < Duration::from_millis(1500),
            "z{z}: {:?}",
            start.elapsed()
        );
        assert!(l.is_some(), "z{z} is drawn");
    }
}

#[test]
fn index_is_charged_within_ten_percent_of_what_it_holds() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // 1,024 lines, each across 8 x 8 zoom-8 tiles: the grid is full, with
    // 65,536 entries. (World pixels at zoom 8 are 65,536 wide.)
    let lon = |x: f64| x / 65536.0 * 360.0 - 180.0;
    let lat = |y: f64| {
        (std::f64::consts::PI * (1.0 - 2.0 * y / 65536.0))
            .sinh()
            .atan()
            .to_degrees()
    };
    let boxes: Vec<Feature> = (0..1024)
        .map(|k| {
            let (c, rw) = (f64::from(k % 32), f64::from(k / 32));
            let (x0, y0) = (c * 2048.0 + 10.0, rw * 2048.0 + 10.0);
            line(
                vec![pt(lat(y0), lon(x0)), pt(lat(y0 + 2028.0), lon(x0 + 2028.0))],
                0.3,
            )
        })
        .collect();
    r.set_layer(&h, A, RING, boxes).unwrap();
    let (charged, held) = r
        .engine
        .plugin_layer_index_probe(A, RING)
        .expect("the layer has an index");
    assert!(held >= 60_000 * 8, "a full grid: {held} bytes");
    let (c, h2) = (charged as f64, held as f64);
    assert!(
        (c - h2).abs() <= h2 * 0.10,
        "charged {charged} bytes, holds {held}"
    );
}

#[test]
fn a_big_polygon_that_does_not_cross_itself_is_still_filled() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    let circle = star_at(900, 1, 20.0, 20.0, 2.0);
    r.set_layer(&h, A, RING, vec![circle]).unwrap();
    let (x, y, _, _) = tile_at(20.0, 20.0, 5);
    let l = r.tile(A, RING, 5, x, y).expect("drawn");
    assert!(!triangles(&l).is_empty());
}

// ------------------------------------------------------------ fix round 3

#[test]
fn replaced_layers_are_not_prepared_nor_kept() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // 40 updates in one second (the clock does not move), each a large
    // layer: the first goes live, the others replace each other as the
    // held one.
    let big = |k: usize| -> Vec<Feature> {
        (0..1500)
            .map(|i| {
                star_at(
                    30,
                    7,
                    10.0 + (i % 40) as f64 * 0.2,
                    10.0 + (i / 40) as f64 * 0.2 + k as f64 * 1e-4,
                    0.05,
                )
            })
            .collect()
    };
    for k in 0..40 {
        r.set_layer(&h, A, RING, big(k)).unwrap();
    }
    // What is made is the live version only; what is kept is the live one
    // and the held one, never the 38 that were replaced.
    wait_until("the workers are done", || {
        r.engine.plugin_layer_versions().0 <= 2
    });
    let (alive, prepared) = r.engine.plugin_layer_versions();
    assert!(alive <= 2, "{alive} versions in memory");
    assert!(
        prepared <= 1,
        "{prepared} indexes made for versions that never lived"
    );
    // The held one goes live a second later, and is made then.
    r.advance_ms(1000);
    wait_until("the held version is made", || {
        r.engine.plugin_layer_versions().1 == 2
    });
    assert!(r.engine.plugin_layer_versions().0 <= 2);
}

/// A big zone: four long straight sides and a coast of `n` detailed
/// points in one corner (a graph over longitude, so it never crosses).
fn zone(n: usize) -> Feature {
    zone_coast(n, 0.01, 0.03)
}

/// The same with the coast's wave (radians a vertex, degrees high) chosen.
fn zone_coast(n: usize, wave: f64, amp: f64) -> Feature {
    let mut pts: Vec<LatLon> = (0..n)
        .map(|i| {
            let x = 0.4 * i as f64 / (n - 1) as f64;
            pt(amp * (i as f64 * wave).sin(), x)
        })
        .collect();
    pts.push(pt(0.0, 10.0));
    pts.push(pt(10.0, 10.0));
    pts.push(pt(10.0, 0.0));
    Feature {
        geometry: Geometry::Polygon {
            points: pts,
            width_mm: 0.3,
            style: LineStyle::Solid,
            fill_alpha: 255,
        },
        ..dot(0.0, 0.0)
    }
}

#[test]
fn a_zone_with_a_detailed_coast_is_filled_in_every_tile() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![zone(5000)]).unwrap();
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    // The middle, the coast corner, and a straight edge.
    for (lat, lon) in [(5.0, 5.0), (0.1, 0.2), (0.5, 8.0)] {
        let (x, y, _, _) = tile_at(lat, lon, 7);
        let start = Instant::now();
        let l = r
            .tile(A, RING, 7, x, y)
            .unwrap_or_else(|| panic!("tile at {lat},{lon} is drawn"));
        assert!(
            start.elapsed() < Duration::from_millis(1500),
            "{:?}",
            start.elapsed()
        );
        assert!(!triangles(&l).is_empty(), "tile at {lat},{lon} is filled");
    }
    assert_eq!(r.engine.plugin_layer_fills_skipped(), 0);
}

#[test]
fn a_skipped_fill_is_logged_once_per_feature() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    r.set_layer(&h, A, RING, vec![star_at(999, 499, 20.0, 20.0, 2.0)])
        .unwrap();
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    for (dx, dy) in [(0, 0), (1, 0), (0, 1)] {
        let (x, y, _, _) = tile_at(20.0, 20.0, 5);
        let _ = r.engine.plugin_layer_tile(A, RING, 5, x + dx, y + dy, PPM);
    }
    let n = sink
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains("not filled"))
        .count();
    assert_eq!(n, 1, "{:?}", sink.lock().unwrap());
}

// ------------------------------------------------------------ fix round 4

#[test]
fn a_zone_with_a_very_detailed_coast_is_filled() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // The harsh coast of the first try: a wave every 2 vertices, which is
    // well over 1,000 vertices in the corner tile after the simplify, but
    // never crosses itself.
    r.set_layer(&h, A, RING, vec![zone_coast(5000, 0.5, 0.02)])
        .unwrap();
    for (lat, lon) in [(0.1, 0.2), (5.0, 5.0)] {
        let (x, y, _, _) = tile_at(lat, lon, 7);
        let start = Instant::now();
        let l = r.tile(A, RING, 7, x, y).expect("drawn");
        assert!(
            start.elapsed() < Duration::from_millis(1500),
            "{:?}",
            start.elapsed()
        );
        assert!(!triangles(&l).is_empty(), "tile at {lat},{lon} is filled");
    }
}

#[test]
fn skipped_fill_lines_are_rate_limited() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A], &[(RING, "Ring")]);
    // 1,000 small stars, about 5,000 crossings each: none is filled.
    let stars: Vec<Feature> = (0..1000)
        .map(|k| star_at(101, 50, 20.0 + k as f64 * 1e-5, 20.0, 0.05))
        .collect();
    for (k, chunk) in stars.chunks(250).enumerate() {
        r.part(&h, A, RING, k as u32, chunk.to_vec()).unwrap();
    }
    r.commit(&h, A, RING, 4).unwrap();
    let sink: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = sink.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |l: &str| {
        s.lock().unwrap().push(l.to_string())
    }));
    let (x, y, _, _) = tile_at(20.0, 20.0, 9);
    let _ = r.engine.plugin_layer_tile(A, RING, 9, x, y, PPM).unwrap();
    let n = sink
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains("not filled"))
        .count();
    assert!(n >= 1, "the first ones are said");
    assert!(
        n <= dhruva_engine::plugins::services::LOG_LINES_PER_SECOND as usize,
        "{n} lines"
    );
}
