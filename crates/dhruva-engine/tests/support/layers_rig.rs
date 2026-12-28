// SPDX-License-Identifier: GPL-3.0-or-later
//! The rig and the feature makers of the plugin layer tests, shared by
//! `plugin_layers.rs` and `plugin_perf.rs`.
#![allow(dead_code)]

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common::FakeClock;
use crate::fake_host::{FakeHost, FakeLauncher};
use dhruva_core::{LatLon as GeoLatLon, lonlat_to_world_px};
use dhruva_engine::plugins::{
    PluginCode, PluginEvent, PluginHooks, PluginLayerInfo, PluginState, PluginTime,
};
use dhruva_engine::{Engine, EngineEvent, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use dhruva_s52::drawlist::{DrawItem, DrawList};
use tempfile::TempDir;

pub const WAIT: Duration = Duration::from_secs(20);
pub const PPM: f32 = 96.0 / 25.4;

pub fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::yield_now();
    }
}

pub struct FakeCode;

impl PluginCode for FakeCode {
    fn wasm(&self, id: &str) -> std::io::Result<Vec<u8>> {
        Ok(format!("wasm:{id}").into_bytes())
    }
}

pub fn plug(id: &str) -> InstalledPlugin {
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

pub const A: &str = "org.a";
pub const B: &str = "org.b";
pub const C: &str = "org.c";
pub const RING: &str = "ring";

pub fn offers_layers(layers: &[(&str, &str)]) -> Offers {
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

pub fn is_load(m: &ToHost) -> bool {
    matches!(m, ToHost::Load { .. })
}

pub struct Rig {
    pub dir: TempDir,
    pub time: PluginTime,
    /// The engine's wall clock (UTC): what "now" is for a time-based layer.
    pub clock: FakeClock,
    pub hosts: Receiver<FakeHost>,
    pub launcher: FakeLauncher,
    pub engine: Engine,
    pub next_req: Mutex<u64>,
}

impl Rig {
    /// A rig for CI tests: the tile budget is 60 s, so no result depends
    /// on how fast the machine is. Tests of the budget set their own.
    pub fn new(plugins: Vec<InstalledPlugin>) -> Rig {
        let r = Rig::with_real_budget(plugins);
        r.engine.plugin_set_tile_budget_ms(60_000);
        r
    }

    /// A rig with the real 500 ms tile budget (the perf tests).
    pub fn with_real_budget(plugins: Vec<InstalledPlugin>) -> Rig {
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
        let mut cfg = crate::common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
        cfg.plugin_hooks = PluginHooks {
            time: Some(time.clone()),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            ..Default::default()
        };
        let engine = crate::common::open(cfg);
        Rig {
            dir,
            time,
            clock,
            hosts,
            launcher,
            engine,
            next_req: Mutex::new(1),
        }
    }

    pub fn data(&self) -> std::path::PathBuf {
        self.dir.path().join("data")
    }

    pub fn strikes(&self, id: &str) -> usize {
        PluginStore::open(&self.data()).unwrap().strikes(id).len()
    }

    pub fn advance_ms(&self, ms: u64) {
        self.time.advance(Duration::from_millis(ms));
        self.engine.plugins_barrier();
    }

    pub fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    /// A host that has loaded each plugin, offering the layers.
    pub fn up(&self, ids: &[&str], layers: &[(&str, &str)]) -> FakeHost {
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
                tools: Vec::new(),
            });
        }
        for id in ids {
            wait_until(&format!("{id} running"), || {
                self.state(id) == Some(PluginState::Running)
            });
        }
        h
    }

    pub fn send(&self, h: &FakeHost, plugin: &str, request: Request) -> u64 {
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

    pub fn reply(&self, h: &FakeHost, n: u64) -> Result<Reply, HostError> {
        let Some(ToHost::Reply { result, .. }) = h.wait_for(
            WAIT,
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
        ) else {
            panic!("no answer to {n}")
        };
        result
    }

    pub fn ask(&self, h: &FakeHost, plugin: &str, request: Request) -> Result<Reply, HostError> {
        let n = self.send(h, plugin, request);
        self.reply(h, n)
    }

    pub fn set_layer(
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
                times: Vec::new(),
                layer: layer.into(),
                features,
            }),
        )
    }

    pub fn part(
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
                times: Vec::new(),
                layer: layer.into(),
                seq,
                features,
            }),
        )
    }

    pub fn commit(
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

    /// A time-based layer in one message.
    pub fn set_timed_layer(
        &self,
        h: &FakeHost,
        plugin: &str,
        layer: &str,
        features: Vec<(Feature, i64, i64)>,
    ) -> Result<Reply, HostError> {
        let (features, times) = split_timed(features);
        self.ask(
            h,
            plugin,
            Request::SetLayer(LayerData {
                layer: layer.into(),
                features,
                times,
            }),
        )
    }

    /// One part of a time-based layer.
    pub fn timed_part(
        &self,
        h: &FakeHost,
        plugin: &str,
        layer: &str,
        seq: u32,
        features: Vec<(Feature, i64, i64)>,
    ) -> Result<Reply, HostError> {
        let (features, times) = split_timed(features);
        self.ask(
            h,
            plugin,
            Request::LayerPart(LayerPart {
                layer: layer.into(),
                seq,
                features,
                times,
            }),
        )
    }

    /// The engine's "now", in UTC milliseconds.
    pub fn now_ms(&self) -> i64 {
        self.clock.now().timestamp_millis()
    }

    /// A tile at a chart time (`None`: now).
    pub fn tile_time(
        &self,
        plugin: &str,
        layer: &str,
        z: u8,
        x: u32,
        y: u32,
        chart_time_ms: Option<i64>,
    ) -> Option<DrawList> {
        self.engine
            .plugin_layer_tile_at(plugin, layer, z, x, y, PPM, chart_time_ms)
            .expect("tile")
            .map(|b| DrawList::decode(&b).expect("a valid draw list"))
    }

    pub fn layer(&self, plugin: &str, layer: &str) -> Option<PluginLayerInfo> {
        self.engine
            .plugin_layers()
            .into_iter()
            .find(|l| l.plugin == plugin && l.layer == layer)
    }

    pub fn features(&self, plugin: &str, layer: &str) -> Option<usize> {
        self.engine
            .plugin_layer_stats(plugin, layer)
            .map(|s| s.features)
    }

    pub fn tile(&self, plugin: &str, layer: &str, z: u8, x: u32, y: u32) -> Option<DrawList> {
        self.engine
            .plugin_layer_tile(plugin, layer, z, x, y, PPM)
            .expect("tile")
            .map(|b| DrawList::decode(&b).expect("a valid draw list"))
    }
}

/// A feature and its range, as the tests give them.
pub fn split_timed(features: Vec<(Feature, i64, i64)>) -> (Vec<Feature>, Vec<TimeRange>) {
    features
        .into_iter()
        .map(|(f, from_ms, to_ms)| (f, TimeRange { from_ms, to_ms }))
        .unzip()
}

pub fn pt(lat: f64, lon: f64) -> LatLon {
    LatLon {
        lat_deg: lat,
        lon_deg: lon,
    }
}

pub fn dot(lat: f64, lon: f64) -> Feature {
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

pub fn labelled(lat: f64, lon: f64, label: &str) -> Feature {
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

pub fn line(points: Vec<LatLon>, width_mm: f32) -> Feature {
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

pub fn area(lat: f64, lon: f64, half_deg: f64, fill_alpha: u8) -> Feature {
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
pub fn tile_at(lat: f64, lon: f64, z: u8) -> (u32, u32, f64, f64) {
    let (wx, wy) = lonlat_to_world_px(GeoLatLon { lat, lon }, z);
    let (x, y) = ((wx / 256.0).floor() as u32, (wy / 256.0).floor() as u32);
    (x, y, wx - f64::from(x) * 256.0, wy - f64::from(y) * 256.0)
}

pub fn triangles(l: &DrawList) -> Vec<(u16, u8)> {
    l.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Triangles { colour, alpha, .. } => Some((*colour, *alpha)),
            _ => None,
        })
        .collect()
}

pub fn lines(l: &DrawList) -> Vec<&Vec<[f32; 2]>> {
    l.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Line { points, .. } => Some(points),
            _ => None,
        })
        .collect()
}

pub fn texts(l: &DrawList) -> Vec<String> {
    l.items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

pub fn changed(rx: &Receiver<EngineEvent>) -> usize {
    rx.try_iter()
        .filter(|e| matches!(e, EngineEvent::Plugins(PluginEvent::LayerChanged { .. })))
        .count()
}

/// 20,000 dots a part: well inside a message, so a host could send them.
pub fn dots(n: usize, seed: f64) -> Vec<Feature> {
    (0..n)
        .map(|i| {
            dot(
                10.0 + (i % 1000) as f64 * 1e-3,
                seed + (i / 1000) as f64 * 1e-3,
            )
        })
        .collect()
}

/// A star polygon {n/m}: every point joins the one m steps on, so the
/// ring crosses itself about n x m times.
pub fn star(n: usize, m: usize, lat: f64, lon: f64, r: f64) -> Feature {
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

/// A star polygon at a given place; `r` is its radius in degrees.
pub fn star_at(n: usize, m: usize, lat: f64, lon: f64, r: f64) -> Feature {
    star(n, m, lat, lon, r)
}

/// A big zone: four long straight sides and a coast of `n` detailed
/// points in one corner (a graph over longitude, so it never crosses).
pub fn zone(n: usize) -> Feature {
    zone_coast(n, 0.01, 0.03)
}

/// The same with the coast's wave (radians a vertex, degrees high) chosen.
pub fn zone_coast(n: usize, wave: f64, amp: f64) -> Feature {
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
