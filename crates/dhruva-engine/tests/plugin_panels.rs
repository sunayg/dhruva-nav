// SPDX-License-Identifier: GPL-3.0-or-later
//! Panels and notices (plan Task 11). A fake host plays the plugin host; the
//! plugin clock is a test clock, so rates and the one-a-minute notice take no
//! real time.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::notices::{clean_text, clean_title};
use dhruva_engine::plugins::{
    NoticeView, PluginCode, PluginEvent, PluginHooks, PluginState, PluginTime,
};
use dhruva_engine::{Engine, EngineEvent, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(10);

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

struct FakeCode;

impl PluginCode for FakeCode {
    fn wasm(&self, id: &str) -> std::io::Result<Vec<u8>> {
        Ok(format!("wasm:{id}").into_bytes())
    }
}

fn plug(id: &str, perms: &[Permission]) -> InstalledPlugin {
    InstalledPlugin {
        id: id.to_string(),
        version: "1.0.0".into(),
        sha256: [1; 32],
        key: None,
        source: InstallSource::File,
        on: true,
        granted: perms.to_vec(),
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
const NOTICES: &[Permission] = &[Permission::Notices];

fn offers_panels(panels: &[&str]) -> Offers {
    Offers {
        layers: vec![],
        panels: panels
            .iter()
            .map(|p| PanelInfo {
                id: (*p).to_string(),
                title: (*p).to_string(),
                menu: true,
            })
            .collect(),
        commands: vec![],
        settings_schema: None,
        wants: vec![],
    }
}

fn is_load(m: &ToHost) -> bool {
    matches!(m, ToHost::Load { .. })
}

fn is_ui(m: &ToHost) -> bool {
    matches!(
        m,
        ToHost::Call {
            call: Call::Ui { .. },
            ..
        }
    )
}

struct Rig {
    dir: TempDir,
    time: PluginTime,
    hosts: Receiver<FakeHost>,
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
        Rig::open_in(dir)
    }

    fn open_in(dir: TempDir) -> Rig {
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
            engine,
            next_req: Mutex::new(1),
        }
    }

    /// Stop the engine and start another on the same folder.
    fn restart(self) -> Rig {
        let Rig { dir, engine, .. } = self;
        drop(engine);
        Rig::open_in(dir)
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

    /// Move plugin time on, two seconds at a time, each time waiting for the
    /// auto-answering host's Pong: the host is alive, only slow in real
    /// time, and must not be taken for dead (10 s without an answer).
    fn advance(&self, secs: u64) {
        let mut left = secs * 1000;
        while left > 0 {
            let step = left.min(2000);
            let before = self.engine.plugin_pongs();
            self.advance_ms(step);
            if step == 2000 {
                let end = Instant::now() + WAIT;
                while self.engine.plugin_pongs() == before && Instant::now() < end {
                    std::thread::yield_now();
                }
                self.engine.plugins_barrier();
            }
            left -= step;
        }
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    /// A host that has loaded each plugin, offering `panels`.
    fn up(&self, ids: &[&str], panels: &[&str]) -> FakeHost {
        let h = self.hosts.recv_timeout(WAIT).expect("a host was launched");
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers_panels(panels),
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

    fn ask(&self, h: &FakeHost, plugin: &str, request: Request) -> Result<Reply, HostError> {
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
        let Some(ToHost::Reply { result, .. }) = h.wait_for(
            WAIT,
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
        ) else {
            panic!("no answer to {n}")
        };
        result
    }

    fn set_panel(
        &self,
        h: &FakeHost,
        plugin: &str,
        panel: &str,
        tree: UiNode,
    ) -> Result<Reply, HostError> {
        self.ask(
            h,
            plugin,
            Request::SetPanel {
                panel: panel.into(),
                tree,
            },
        )
    }

    fn notice(&self, h: &FakeHost, plugin: &str, title: &str, text: &str, sound: bool) {
        let r = self.ask(
            h,
            plugin,
            Request::Notice(Notice {
                title: title.into(),
                text: text.into(),
                level: Level::Info,
                sound,
            }),
        );
        assert_eq!(r, Ok(Reply::Done));
    }
}

fn node(id: &str, kind: UiKind, kids: Vec<UiNode>) -> UiNode {
    UiNode::new(id, kind, kids)
}

fn text(id: &str, s: &str) -> UiNode {
    node(
        id,
        UiKind::Text {
            text: s.into(),
            style: TextStyle::Body,
        },
        vec![],
    )
}

fn col(id: &str, kids: Vec<UiNode>) -> UiNode {
    node(id, UiKind::Column, kids)
}

/// A chain of `depth` columns (a lone node is depth 1).
fn chain(depth: usize) -> UiNode {
    let mut n = col(&format!("c{depth}"), vec![]);
    for i in (1..depth).rev() {
        n = col(&format!("c{i}"), vec![n]);
    }
    n
}

fn shown(rx: &Receiver<EngineEvent>) -> Vec<NoticeView> {
    rx.try_iter()
        .filter_map(|e| match e {
            EngineEvent::Plugins(PluginEvent::Notice(n)) => Some(n),
            _ => None,
        })
        .collect()
}

fn panel_events(rx: &Receiver<EngineEvent>) -> usize {
    rx.try_iter()
        .filter(|e| matches!(e, EngineEvent::Plugins(PluginEvent::PanelChanged { .. })))
        .count()
}

// ---------------------------------------------------------------- panels

#[test]
fn panel_tree_stored_and_served() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.up(&[A, B], &["main"]);
    let tree = col(
        "root",
        vec![
            text("t1", "Hello\u{202E}\nthere"),
            node(
                "go",
                UiKind::Button {
                    label: "Go\u{0}".into(),
                    style: ButtonStyle::Primary,
                },
                vec![],
            ),
        ],
    );
    assert_eq!(r.set_panel(&h, A, "main", tree), Ok(Reply::Done));
    let got = r
        .engine
        .plugin_panel(A, "main")
        .expect("the panel is served");
    assert_eq!(got.id, "root");
    assert_eq!(got.children.len(), 2);
    // Untrusted text: control and format characters are gone.
    assert_eq!(
        got.children[0].kind,
        UiKind::Text {
            text: "Hello  there".into(),
            style: TextStyle::Body
        }
    );
    assert_eq!(
        got.children[1].kind,
        UiKind::Button {
            label: "Go ".into(),
            style: ButtonStyle::Primary
        }
    );
    // A panel it did not offer is refused and not stored; another plugin's
    // panel is not served under this name.
    let r2 = r.set_panel(&h, A, "other", col("x", vec![]));
    assert!(matches!(r2, Err(HostError::InvalidInput(_))), "{r2:?}");
    assert!(r.engine.plugin_panel(A, "other").is_none());
    assert!(r.engine.plugin_panel(B, "main").is_none());
    assert!(r.engine.plugin_panel("org.nobody", "main").is_none());
}

#[test]
fn update_node_replaces_by_id() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let tree = col(
        "root",
        vec![
            text("a", "one"),
            col("box", vec![text("b", "two"), text("c", "three")]),
        ],
    );
    assert_eq!(r.set_panel(&h, A, "main", tree), Ok(Reply::Done));
    let new_b = col("b", vec![text("b1", "x"), text("b2", "y")]);
    assert_eq!(
        r.ask(
            &h,
            A,
            Request::UpdateNode {
                panel: "main".into(),
                node: new_b.clone()
            }
        ),
        Ok(Reply::Done)
    );
    let got = r.engine.plugin_panel(A, "main").unwrap();
    let expect = col(
        "root",
        vec![
            text("a", "one"),
            col("box", vec![new_b, text("c", "three")]),
        ],
    );
    assert_eq!(got, expect);
}

#[test]
fn update_node_unknown_id_refused_without_strike() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    // No panel set yet.
    let none = r.ask(
        &h,
        A,
        Request::UpdateNode {
            panel: "main".into(),
            node: text("a", "x"),
        },
    );
    assert!(matches!(none, Err(HostError::InvalidInput(_))), "{none:?}");
    let tree = col("root", vec![text("a", "one")]);
    assert_eq!(r.set_panel(&h, A, "main", tree.clone()), Ok(Reply::Done));
    let bad = r.ask(
        &h,
        A,
        Request::UpdateNode {
            panel: "main".into(),
            node: text("nope", "x"),
        },
    );
    assert!(matches!(bad, Err(HostError::InvalidInput(_))), "{bad:?}");
    assert_eq!(r.engine.plugin_panel(A, "main"), Some(tree));
    assert_eq!(r.strikes(A), 0, "an unknown id is an error, not a strike");
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
fn deep_panel_plugin_is_refused_and_struck() {
    // A tree 16 deep is the most there is. The plugin then replaces a leaf
    // by a subtree that makes the whole 17 deep (what `bad/deep-panel` does
    // in one go; the host stops that one before it is sent, and the wire
    // cannot carry a deeper tree, so the engine meets depth only here).
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["deep"]);
    let ok = chain(MAX_PANEL_DEPTH);
    assert_eq!(r.set_panel(&h, A, "deep", ok.clone()), Ok(Reply::Done));
    let leaf = format!("c{MAX_PANEL_DEPTH}");
    let res = r.ask(
        &h,
        A,
        Request::UpdateNode {
            panel: "deep".into(),
            node: col(&leaf, vec![text("t", "x")]),
        },
    );
    assert_eq!(res, Err(HostError::InvalidInput("too deep".into())));
    // The previous panel stays; the plugin has a strike and still runs
    // (one strike is not three).
    assert_eq!(r.engine.plugin_panel(A, "deep"), Some(ok));
    assert_eq!(r.strikes(A), 1);
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert!(r.hosts.try_recv().is_err(), "the host was not restarted");
}

/// Bad panel data that reaches the engine anyway (a host that did not stop
/// it) refuses that one message. It never ends the shared host, strikes
/// anybody or touches the other plugin.
#[test]
fn bad_panel_data_is_refused_without_ending_the_host() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.up(&[A, B], &["main"]);
    let good = col("root", vec![text("a", "fine")]);
    assert_eq!(r.set_panel(&h, B, "main", good.clone()), Ok(Reply::Done));
    let ll = |lat_deg, lon_deg| LatLon { lat_deg, lon_deg };
    let bad_trees = [
        // The old Value, with NaN.
        col(
            "root",
            vec![node(
                "v",
                UiKind::Value {
                    label: "x".into(),
                    number: f64::NAN,
                    quantity: Quantity::Count,
                },
                vec![],
            )],
        ),
        // A data table with a NaN cell and an off-globe position.
        col(
            "root",
            vec![node(
                "t",
                UiKind::DataTable {
                    columns: vec!["a".into(), "b".into()],
                    rows: vec![vec![
                        Cell::Number(f64::NAN, Quantity::Count),
                        Cell::Position(ll(95.0, 0.0)),
                    ]],
                },
                vec![],
            )],
        ),
        // An area box off the globe.
        col(
            "root",
            vec![node(
                "b",
                UiKind::Area {
                    label: "x".into(),
                    at: Some(GeoBox {
                        south_deg: 0.0,
                        west_deg: 0.0,
                        north_deg: 120.0,
                        east_deg: 1.0,
                    }),
                },
                vec![],
            )],
        ),
        // A data chart with an infinite point.
        col(
            "root",
            vec![node(
                "c",
                UiKind::DataChart {
                    kind: ChartKind::Line,
                    x: Axis::DistanceNm,
                    y: Quantity::HeightM,
                    series: vec![Series {
                        name: "s".into(),
                        points: vec![(0.0, f64::INFINITY)],
                    }],
                },
                vec![],
            )],
        ),
    ];
    for tree in bad_trees {
        let res = r.set_panel(&h, A, "main", tree.clone());
        assert!(matches!(res, Err(HostError::InvalidInput(_))), "{res:?}");
        // The same data as the update of one node.
        let first = r.set_panel(&h, A, "main", col("root", vec![text("a", "ok")]));
        assert_eq!(first, Ok(Reply::Done));
        let upd = r.ask(
            &h,
            A,
            Request::UpdateNode {
                panel: "main".into(),
                node: tree.children[0].clone(),
            },
        );
        assert!(matches!(upd, Err(HostError::InvalidInput(_))), "{upd:?}");
    }
    // Nobody was struck, the host is the same one, both plugins run, and the
    // other plugin's panel and answers are as they were.
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.strikes(B), 0);
    assert!(r.hosts.try_recv().is_err(), "the host was not restarted");
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert_eq!(r.state(B), Some(PluginState::Running));
    assert_eq!(r.engine.plugin_panel(B, "main"), Some(good));
    let again = col("root", vec![text("a", "two")]);
    assert_eq!(r.set_panel(&h, B, "main", again.clone()), Ok(Reply::Done));
    assert_eq!(r.engine.plugin_panel(B, "main"), Some(again));
    // The plugin that sent bad data may send good data.
    let good_a = col("root", vec![text("a", "good now")]);
    assert_eq!(r.set_panel(&h, A, "main", good_a.clone()), Ok(Reply::Done));
    assert_eq!(r.engine.plugin_panel(A, "main"), Some(good_a));
}

/// The same for a variation read, a marks-in-box read and a progress report
/// with a bad value: that plugin's message is answered `invalid-input`;
/// the host, the other plugin and the strike count are untouched.
#[test]
fn bad_request_values_are_refused_without_ending_the_host() {
    let r = Rig::new(vec![
        plug(A, &[Permission::Position, Permission::RoutesRead]),
        plug(B, &[]),
    ]);
    let h = r.up(&[A, B], &["main"]);
    let good = col("root", vec![text("a", "fine")]);
    assert_eq!(r.set_panel(&h, B, "main", good.clone()), Ok(Reply::Done));
    let bad = [
        Request::ReadVariation(LatLon {
            lat_deg: f64::NAN,
            lon_deg: 0.0,
        }),
        Request::ReadVariation(LatLon {
            lat_deg: 0.0,
            lon_deg: 200.0,
        }),
        Request::ReadMarksInBox {
            south_deg: 0.0,
            west_deg: f64::INFINITY,
            north_deg: 1.0,
            east_deg: 1.0,
            max: 10,
        },
        Request::ReadMarksInBox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 95.0,
            east_deg: 1.0,
            max: 10,
        },
        Request::Progress {
            job: 1,
            fraction: Some(f32::NAN),
            text: String::new(),
        },
        Request::Progress {
            job: 1,
            fraction: Some(1.5),
            text: String::new(),
        },
    ];
    for request in bad {
        let res = r.ask(&h, A, request.clone());
        assert!(
            matches!(res, Err(HostError::InvalidInput(_))),
            "{request:?}: {res:?}"
        );
    }
    // Good values from the same plugin are still answered.
    let ok = r.ask(
        &h,
        A,
        Request::ReadVariation(LatLon {
            lat_deg: 10.0,
            lon_deg: 10.0,
        }),
    );
    assert!(
        !matches!(ok, Err(HostError::InvalidInput(_))),
        "a good position is not refused as bad: {ok:?}"
    );
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.strikes(B), 0);
    assert!(r.hosts.try_recv().is_err(), "the host was not restarted");
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert_eq!(r.state(B), Some(PluginState::Running));
    assert_eq!(r.engine.plugin_panel(B, "main"), Some(good));
    let again = col("root", vec![text("a", "two")]);
    assert_eq!(r.set_panel(&h, B, "main", again.clone()), Ok(Reply::Done));
    assert_eq!(r.engine.plugin_panel(B, "main"), Some(again));
}

/// The ids and strings a plugin chooses: a bad one refuses that one message.
/// The host is not stopped, nobody is struck, the other plugin is untouched.
#[test]
fn bad_ids_and_strings_are_refused_without_ending_the_host() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.up(&[A, B], &["main"]);
    let good = col("root", vec![text("a", "fine")]);
    assert_eq!(r.set_panel(&h, B, "main", good.clone()), Ok(Reply::Done));
    let long = "x".repeat(MAX_ID_BYTES + 1);
    let bad = [
        // An empty node id, a node id with a control character.
        Request::SetPanel {
            panel: "main".into(),
            tree: col("root", vec![text("", "x")]),
        },
        Request::UpdateNode {
            panel: "main".into(),
            node: text("a\nb", "x"),
        },
        // Panel and layer ids: empty, long.
        Request::SetPanel {
            panel: String::new(),
            tree: col("root", vec![]),
        },
        Request::RemoveLayer(String::new()),
        Request::RemoveLayer(long.clone()),
        Request::LayerCommit {
            layer: "a\u{7}".into(),
            parts: 1,
        },
        // Read ids.
        Request::ReadRoute(long.clone()),
        // A fetch with a URL over 2048 bytes, a header over its limit.
        Request::Fetch(FetchRequest {
            method: HttpMethod::Get,
            url: format!("https://example.org/{}", "a".repeat(2048)),
            headers: vec![],
            body: vec![],
            to_file: None,
        }),
        Request::Fetch(FetchRequest {
            method: HttpMethod::Get,
            url: "https://example.org/".into(),
            headers: vec![("k".into(), "v".repeat(4097))],
            body: vec![],
            to_file: None,
        }),
        // A file picker with a long title or extension.
        Request::PickFile {
            title: "t".repeat(201),
            extensions: vec![],
        },
        Request::PickFile {
            title: "t".into(),
            extensions: vec!["e".repeat(17)],
        },
    ];
    for request in bad {
        let res = r.ask(&h, A, request.clone());
        assert!(
            matches!(res, Err(HostError::InvalidInput(_))),
            "{request:?}: {res:?}"
        );
    }
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.strikes(B), 0);
    assert!(r.hosts.try_recv().is_err(), "the host was not restarted");
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert_eq!(r.state(B), Some(PluginState::Running));
    assert_eq!(r.engine.plugin_panel(B, "main"), Some(good));
    let again = col("root", vec![text("a", "two")]);
    assert_eq!(r.set_panel(&h, B, "main", again.clone()), Ok(Reply::Done));
    assert_eq!(r.engine.plugin_panel(B, "main"), Some(again));
}

/// A plugin that offers an id with a control character is stopped (no
/// strike); the other plugin in the same host loads and runs.
#[test]
fn bad_offers_stop_only_that_plugin() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.hosts.recv_timeout(WAIT).expect("a host was launched");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    for _ in 0..2 {
        let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
            panic!("no load")
        };
        let bad = plugin.0 == A;
        h.send(&FromHost::Loaded {
            plugin,
            offers: offers_panels(&[if bad { "ma\nin" } else { "main" }]),
            compiled: None,
        });
    }
    wait_until("B running", || r.state(B) == Some(PluginState::Running));
    wait_until("A stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.strikes(B), 0);
    assert!(r.hosts.try_recv().is_err(), "the host was not restarted");
    let tree = col("root", vec![text("a", "fine")]);
    assert_eq!(r.set_panel(&h, B, "main", tree.clone()), Ok(Reply::Done));
    assert_eq!(r.engine.plugin_panel(B, "main"), Some(tree));
}

#[test]
fn over_256_kib_panel_refused_and_struck() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let small = col("root", vec![text("a", "small")]);
    assert_eq!(r.set_panel(&h, A, "main", small.clone()), Ok(Reply::Done));
    // 300 text nodes of 1,000 bytes: over 256 KiB, under 2,000 nodes.
    let big = col(
        "root",
        (0..300)
            .map(|i| text(&format!("t{i}"), &"x".repeat(1000)))
            .collect(),
    );
    let res = r.set_panel(&h, A, "main", big);
    assert_eq!(res, Err(HostError::InvalidInput("too big".into())));
    assert_eq!(r.engine.plugin_panel(A, "main"), Some(small));
    assert_eq!(r.strikes(A), 1);
    // The host was not killed for it: it still answers.
    assert_eq!(
        r.set_panel(&h, A, "main", col("root", vec![])),
        Ok(Reply::Done)
    );
}

#[test]
fn panel_events_coalesced_to_ten_per_second() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let rx = r.engine.subscribe();
    // 99 changes, 10 ms apart: the first second of plugin time.
    for i in 0..99 {
        let tree = col("root", vec![text("a", &format!("v{i}"))]);
        assert_eq!(r.set_panel(&h, A, "main", tree), Ok(Reply::Done));
        r.advance_ms(10);
    }
    let n = panel_events(&rx);
    assert_eq!(n, 10, "at 0, 100, ... 900 ms, and no more");
    // The app is told of the last one too, and sees the latest tree.
    r.advance_ms(100);
    assert_eq!(panel_events(&rx), 1, "the latest change is announced");
    let got = r.engine.plugin_panel(A, "main").unwrap();
    assert_eq!(got.children[0], text("a", "v98"));
    // And then it is quiet.
    r.advance(5);
    assert_eq!(panel_events(&rx), 0);
}

// ---------------------------------------------------------------- notices

#[test]
fn notice_flood_shows_one_per_minute_with_count() {
    let r = Rig::new(vec![plug(A, NOTICES)]);
    let h = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    // `bad/notice-flood` raises 1,000 in a row, in one instant. Only 100 a
    // second get past the engine's call limit (the plugin is told "rate
    // limited" for the rest, and ignores it); the 900 that do not are still
    // counted as folded.
    for i in 0..1000 {
        let res = r.ask(
            &h,
            A,
            Request::Notice(Notice {
                title: format!("Notice {i}"),
                text: "Flood".into(),
                level: Level::Info,
                sound: false,
            }),
        );
        if i < 100 {
            assert_eq!(res, Ok(Reply::Done));
        } else {
            assert_eq!(res, Err(HostError::RateLimited));
        }
    }
    let first = shown(&rx);
    assert_eq!(first.len(), 1, "one shown at once");
    assert_eq!(first[0].title, "Notice 0");
    assert_eq!(first[0].folded, 0);
    assert_eq!(first[0].plugin, A);
    // Not yet a minute from the first one.
    r.advance(58);
    assert!(shown(&rx).is_empty());
    r.advance(2);
    let next = shown(&rx);
    assert_eq!(next.len(), 1, "the next one, after a minute");
    // The latest one the engine took is shown; the 998 others are folded
    // (1 to 98 into it, and the 900 refused for their rate).
    assert_eq!(next[0].title, "Notice 99");
    assert_eq!(next[0].folded, 998);
    assert!(next[0].id > first[0].id);
    // And then nothing more.
    r.advance(300);
    assert!(shown(&rx).is_empty());
}

#[test]
fn muted_plugin_notice_has_no_sound() {
    let r = Rig::new(vec![plug(A, NOTICES), plug(B, &[])]);
    let h = r.up(&[A, B], &[]);
    let rx = r.engine.subscribe();
    r.notice(&h, A, "Wind", "Over 25 kn", true);
    let a = shown(&rx);
    assert_eq!(a.len(), 1);
    assert!(a[0].sound, "a plugin that may, and is not muted, has sound");
    assert_eq!(a[0].level, Level::Info);
    r.engine.plugin_mute_notices(A, true).unwrap();
    r.advance(61);
    r.notice(&h, A, "Wind", "Over 30 kn", true);
    let a = shown(&rx);
    assert_eq!(a.len(), 1);
    assert!(!a[0].sound, "muted: no sound");
    // Notices permission off (revoked): not shown at all, and no sound.
    r.engine.plugin_mute_notices(A, false).unwrap();
    r.engine
        .plugin_revoke(A, Permission::Notices, true)
        .unwrap();
    r.advance(61);
    let res = r.ask(
        &h,
        A,
        Request::Notice(Notice {
            title: "x".into(),
            text: "y".into(),
            level: Level::Info,
            sound: true,
        }),
    );
    assert_eq!(res, Err(HostError::NotAllowed));
    assert!(shown(&rx).is_empty());
    // B never had the permission.
    assert!(matches!(
        r.ask(
            &h,
            B,
            Request::Notice(Notice {
                title: "x".into(),
                text: "y".into(),
                level: Level::Info,
                sound: true
            })
        ),
        Err(HostError::NotAllowed)
    ));
}

#[test]
fn notice_text_truncated_and_control_chars_removed() {
    // The cut is on a character boundary, in characters, not bytes.
    let t = clean_title(&"é".repeat(120));
    assert_eq!(t.chars().count(), 80);
    let x = clean_text(&"\u{1F600}".repeat(500));
    assert_eq!(x.chars().count(), 300);
    assert!(x.is_char_boundary(x.len()));
    // Controls, line breaks and bidi/format characters are gone.
    assert_eq!(
        clean_text("a\nb\r\tc\u{202E}d\u{200B}e\u{0}f"),
        "a b  c d e f"
    );
    // The strip comes before the cut: a control character is a space, and
    // it counts as one of the 80.
    let padded = format!("{}{}", "\u{0}".repeat(50), "z".repeat(100));
    assert_eq!(
        clean_title(&padded),
        format!("{}{}", " ".repeat(50), "z".repeat(30))
    );

    // End to end: what is shown is clean.
    let r = Rig::new(vec![plug(A, NOTICES)]);
    let h = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    r.notice(&h, A, "Ti\u{202E}tle\u{7}", "Li\nne\u{200B}two", false);
    let n = shown(&rx);
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].title, "Ti tle ");
    assert_eq!(n[0].text, "Li ne two");
    // Without a manifest the plugin's name is its id.
    assert_eq!(n[0].plugin_name, A);
}

#[test]
fn notice_level_never_above_warning_and_never_an_alarm() {
    // `Level` has two steps. This match stops compiling the day one is added
    // above Warning, so the cap cannot be forgotten.
    fn cap(l: Level) -> u8 {
        match l {
            Level::Info => 0,
            Level::Warning => 1,
        }
    }
    assert!(cap(Level::Warning) <= 1);

    let r = Rig::new(vec![plug(A, NOTICES)]);
    let h = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    let res = r.ask(
        &h,
        A,
        Request::Notice(Notice {
            title: "Anchor alarm".into(),
            text: "Dragging!".into(),
            level: Level::Warning,
            sound: true,
        }),
    );
    assert_eq!(res, Ok(Reply::Done));
    let events: Vec<EngineEvent> = rx.try_iter().collect();
    assert!(
        events
            .iter()
            .all(|e| matches!(e, EngineEvent::Plugins(PluginEvent::Notice(_)))),
        "only a notice event, no alarm event: {events:?}"
    );
    let n = shown_from(&events);
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].level, Level::Warning);
    // The plugin's name rides with it, so the app can label it.
    assert_eq!(n[0].plugin, A);
}

fn shown_from(events: &[EngineEvent]) -> Vec<NoticeView> {
    events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Plugins(PluginEvent::Notice(n)) => Some(n.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn mute_survives_a_restart() {
    let r = Rig::new(vec![plug(A, NOTICES)]);
    r.engine.plugin_mute_notices(A, true).unwrap();
    assert!(
        PluginStore::open(&r.data())
            .unwrap()
            .get(A)
            .unwrap()
            .unwrap()
            .notices_muted
    );
    let r = r.restart();
    let h = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    r.notice(&h, A, "Wind", "x", true);
    let n = shown(&rx);
    assert_eq!(n.len(), 1);
    assert!(!n[0].sound, "still muted after the restart");
    assert!(
        r.engine.plugin_mute_notices("org.nobody", true).is_err(),
        "an unknown plugin is an error"
    );
}

#[test]
fn notices_kept_for_a_late_subscriber_bounded() {
    let r = Rig::new(vec![plug(A, NOTICES)]);
    let h = r.up(&[A], &[]);
    assert!(r.engine.plugin_notices().is_empty());
    for i in 0..60 {
        r.notice(&h, A, &format!("n{i}"), "t", false);
        r.advance(61);
    }
    // Nobody was subscribed: the latest 50 are still there, oldest first.
    let kept = r.engine.plugin_notices();
    assert_eq!(kept.len(), 50);
    assert_eq!(kept[0].title, "n10");
    assert_eq!(kept[49].title, "n59");
    assert!(kept.windows(2).all(|w| w[0].id < w[1].id));
}

// ---------------------------------------------------------------- plugin_ui

#[test]
fn plugin_ui_reaches_the_plugin_and_refuses_what_does_not_fit() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let tree = col(
        "root",
        vec![
            node(
                "t",
                UiKind::Toggle {
                    label: "On".into(),
                    on: false,
                },
                vec![],
            ),
            node(
                "n",
                UiKind::Number {
                    label: "Step".into(),
                    value: 1.0,
                    min: 0.0,
                    max: 5.0,
                    step: 1.0,
                    quantity: Quantity::Count,
                    slider: false,
                },
                vec![],
            ),
        ],
    );
    assert_eq!(r.set_panel(&h, A, "main", tree), Ok(Reply::Done));
    r.engine
        .plugin_ui(A, "main", "t", UiAction::SetBool(true))
        .unwrap();
    let Some(ToHost::Call {
        call: Call::Ui {
            panel,
            node,
            action,
        },
        ..
    }) = h.wait_for(WAIT, is_ui)
    else {
        panic!("no ui call")
    };
    assert_eq!((panel.as_str(), node.as_str()), ("main", "t"));
    assert_eq!(action, UiAction::SetBool(true));
    // What does not fit the node, or does not exist, is refused.
    assert!(
        r.engine
            .plugin_ui(A, "main", "t", UiAction::SetNumber(1.0))
            .is_err()
    );
    assert!(
        r.engine
            .plugin_ui(A, "main", "n", UiAction::SetNumber(9.0))
            .is_err()
    );
    assert!(
        r.engine
            .plugin_ui(A, "main", "n", UiAction::SetNumber(f64::NAN))
            .is_err()
    );
    assert!(
        r.engine
            .plugin_ui(A, "main", "zzz", UiAction::Press)
            .is_err()
    );
    assert!(r.engine.plugin_ui(A, "nope", "t", UiAction::Press).is_err());
    assert!(
        r.engine
            .plugin_ui("org.nobody", "main", "t", UiAction::Press)
            .is_err()
    );
}

#[test]
fn plugin_ui_busy_when_the_queue_is_full() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let tree = col(
        "root",
        vec![node(
            "b",
            UiKind::Button {
                label: "Go".into(),
                style: ButtonStyle::Normal,
            },
            vec![],
        )],
    );
    assert_eq!(r.set_panel(&h, A, "main", tree), Ok(Reply::Done));
    // The plugin never finishes a call, so they pile up: one running and 64
    // waiting. The next is "plugin busy", at once.
    let mut ok = 0;
    let mut busy = None;
    for _ in 0..200 {
        match r.engine.plugin_ui(A, "main", "b", UiAction::Press) {
            Ok(()) => ok += 1,
            Err(e) => {
                busy = Some(e.to_string());
                break;
            }
        }
        r.engine.plugins_barrier();
    }
    assert!((64..=66).contains(&ok), "{ok} were taken");
    let msg = busy.expect("it refused");
    assert!(msg.contains("plugin busy"), "{msg}");
}

/// The app's Menu lists the panels a running plugin offers, by plugin; a
/// plugin that is turned off offers none.
#[test]
fn offered_panels_are_listed_while_running_only() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let _h = r.up(&[A, B], &["main", "extra"]);
    let list = r.engine.plugin_panel_list();
    let mut want: Vec<(String, String, String, bool)> = [A, B]
        .iter()
        .flat_map(|p| {
            ["extra", "main"]
                .iter()
                .map(move |q| ((*p).to_string(), (*q).to_string(), (*q).to_string(), true))
        })
        .collect();
    want.sort();
    assert_eq!(list, want);
    r.engine.plugin_set_on(A, false).unwrap();
    wait_until("A has no panels", || {
        r.engine.plugin_panel_list().iter().all(|(p, ..)| p != A)
    });
    assert!(r.engine.plugin_panel_list().iter().any(|(p, ..)| p == B));
}

// ---------------------------------------------------- greyed-out controls

fn button(id: &str) -> UiNode {
    node(
        id,
        UiKind::Button {
            label: id.into(),
            style: ButtonStyle::Normal,
        },
        vec![],
    )
}

fn progress(id: &str, job: u64) -> UiNode {
    node(
        id,
        UiKind::Progress {
            job: Some(job),
            fraction: None,
            text: String::new(),
        },
        vec![],
    )
}

fn position(id: &str) -> UiNode {
    node(
        id,
        UiKind::Position {
            label: "To".into(),
            at: None,
            name: None,
        },
        vec![],
    )
}

fn place(lat_deg: f64, name: Option<&str>) -> UiAction {
    UiAction::SetPosition(PickedPlace {
        at: LatLon {
            lat_deg,
            lon_deg: -1.0,
        },
        name: name.map(Into::into),
    })
}

/// The next press the plugin gets: its node and action.
fn next_ui(h: &FakeHost) -> (String, UiAction) {
    match h.wait_for(WAIT, is_ui) {
        Some(ToHost::Call {
            call: Call::Ui { node, action, .. },
            ..
        }) => (node, action),
        other => panic!("no ui call: {other:?}"),
    }
}

#[test]
fn an_action_on_an_off_node_is_dropped_quietly() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let tree = col(
        "root",
        vec![button("go").with_off("Set To first"), button("other")],
    );
    assert_eq!(r.set_panel(&h, A, "main", tree), Ok(Reply::Done));
    r.engine
        .plugin_ui(A, "main", "go", UiAction::Press)
        .expect("a race between the tap and the panel is not an error");
    // Off is looked at before the fit.
    r.engine
        .plugin_ui(A, "main", "go", UiAction::SetBool(true))
        .unwrap();
    r.engine
        .plugin_ui(A, "main", "other", UiAction::Press)
        .unwrap();
    assert_eq!(next_ui(&h).0, "other", "the first call the plugin gets");
    assert_eq!(r.strikes(A), 0);
}

/// A second tap waits while the plugin handles the first, which greys the
/// button. It never arrives, also when the button is on again by then.
#[test]
fn a_waiting_press_goes_when_its_node_is_greyed_out() {
    for on_again in [false, true] {
        let r = Rig::new(vec![plug(A, &[])]);
        let h = r.up(&[A], &["main"]);
        let tree = |go: UiNode| col("root", vec![go, button("other")]);
        assert_eq!(
            r.set_panel(&h, A, "main", tree(button("go"))),
            Ok(Reply::Done)
        );
        for id in ["go", "go", "other"] {
            r.engine.plugin_ui(A, "main", id, UiAction::Press).unwrap();
        }
        let first = h.wait_for(WAIT, is_ui);
        let Some(ToHost::Call { id: call, .. }) = first else {
            panic!("no ui call: {first:?}")
        };
        let off = tree(button("go").with_off("Working"));
        assert_eq!(r.set_panel(&h, A, "main", off), Ok(Reply::Done));
        if on_again {
            assert_eq!(
                r.set_panel(&h, A, "main", tree(button("go"))),
                Ok(Reply::Done)
            );
        }
        h.send(&FromHost::CallDone {
            id: call,
            result: Ok(CallOutput::Done),
        });
        assert_eq!(next_ui(&h).0, "other", "on again: {on_again}");
        assert_eq!(r.strikes(A), 0);
    }
}

#[test]
fn a_node_inside_an_off_section_is_off() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let section = node(
        "s",
        UiKind::Section { title: "S".into() },
        vec![col("c", vec![button("deep")])],
    );
    let tree = col("root", vec![section.with_off(""), button("other")]);
    assert_eq!(r.set_panel(&h, A, "main", tree), Ok(Reply::Done));
    for id in ["deep", "other"] {
        r.engine.plugin_ui(A, "main", id, UiAction::Press).unwrap();
    }
    assert_eq!(next_ui(&h).0, "other");
}

#[test]
fn cancel_works_under_an_off_section() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let tree = col("root", vec![progress("p", 7)]).with_off("Working");
    assert_eq!(r.set_panel(&h, A, "main", tree), Ok(Reply::Done));
    r.engine.plugin_cancel_job(A, 7);
    let m = h.wait_for(WAIT, |m| matches!(m, ToHost::Cancel { .. }));
    assert!(matches!(m, Some(ToHost::Cancel { job: 7, .. })), "{m:?}");
}

#[test]
fn progress_keeps_off_and_hints() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let p = progress("p", 7).with_off("why").with_hint("big", "yes");
    let tree = col("root", vec![p]);
    assert_eq!(r.set_panel(&h, A, "main", tree), Ok(Reply::Done));
    let _ = r.ask(
        &h,
        A,
        Request::Progress {
            job: 7,
            fraction: Some(0.5),
            text: "half".into(),
        },
    );
    let got = r.engine.plugin_panel(A, "main").unwrap();
    let p = &got.children[0];
    assert!(
        matches!(&p.kind, UiKind::Progress { fraction: Some(f), text, .. } if *f == 0.5 && text == "half"),
        "{p:?}"
    );
    assert_eq!(p.off.as_deref(), Some("why"));
    assert_eq!(p.hints, [("big".to_string(), "yes".to_string())]);
}

#[test]
fn off_reason_hints_and_names_are_plain_text() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    let mut p = position("p")
        .with_off("a\u{202e}b\nc")
        .with_hint("x\n", "y\u{7}");
    if let UiKind::Position { name, .. } = &mut p.kind {
        *name = Some("Bay\u{202e}\n".into());
    }
    assert_eq!(r.set_panel(&h, A, "main", p), Ok(Reply::Done));
    let got = r.engine.plugin_panel(A, "main").unwrap();
    let UiKind::Position { name: Some(n), .. } = &got.kind else {
        panic!("{got:?}")
    };
    for s in [
        got.off.as_ref().unwrap(),
        &got.hints[0].0,
        &got.hints[0].1,
        n,
    ] {
        assert!(
            !s.chars().any(|c| c.is_control() || c == '\u{202e}'),
            "{s:?}"
        );
    }
}

#[test]
fn a_place_off_the_globe_or_with_a_long_name_is_refused() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A], &["main"]);
    assert_eq!(r.set_panel(&h, A, "main", position("p")), Ok(Reply::Done));
    let ui = |a| r.engine.plugin_ui(A, "main", "p", a);
    assert!(ui(place(91.0, None)).is_err());
    assert!(ui(place(f64::NAN, None)).is_err());
    assert!(ui(place(50.0, Some(&"x".repeat(201)))).is_err());
    ui(place(50.0, Some(&"é".repeat(200)))).unwrap();
    assert_eq!(next_ui(&h).1, place(50.0, Some(&"é".repeat(200))));
}

// ---------------------------------------------------- a stopped plugin says why

fn free_space(r: &Rig) -> Arc<std::sync::atomic::AtomicU64> {
    let free = Arc::new(std::sync::atomic::AtomicU64::new(10_000 << 20));
    let f = free.clone();
    r.engine.plugin_set_free_space(Arc::new(move || {
        f.load(std::sync::atomic::Ordering::SeqCst)
    }));
    free
}

#[test]
fn a_low_disk_keeps_the_menu_row_with_its_reason_and_it_comes_back() {
    use std::sync::atomic::Ordering;
    let r = Rig::new(vec![plug(A, &[])]);
    let free = free_space(&r);
    let h = r.up(&[A], &["main"]);
    assert_eq!(r.engine.plugin_stopped_panels(), vec![]);

    free.store(100 << 20, Ordering::SeqCst);
    wait_until("stopped for the disk", || {
        r.advance(2);
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    assert!(r.engine.plugin_panel_list().is_empty());
    let stopped = r.engine.plugin_stopped_panels();
    assert_eq!(stopped.len(), 1);
    assert_eq!(
        (stopped[0].plugin.as_str(), stopped[0].panel.as_str()),
        (A, "main")
    );
    assert!(stopped[0].low_storage);
    assert!(matches!(stopped[0].state, PluginState::Stopped { .. }));

    free.store(10_000 << 20, Ordering::SeqCst);
    wait_until("loading again", || {
        r.advance(2);
        h.count(is_load) >= 1 && r.state(A) == Some(PluginState::Starting)
    });
    h.wait_for(WAIT, is_load).expect("a second load");
    h.send(&FromHost::Loaded {
        plugin: PluginId(A.into()),
        offers: offers_panels(&["main"]),
        compiled: None,
    });
    wait_until("running", || r.state(A) == Some(PluginState::Running));
    assert_eq!(r.engine.plugin_panel_list().len(), 1);
    assert_eq!(r.engine.plugin_stopped_panels(), vec![]);
}

#[test]
fn a_plugin_the_person_switched_off_leaves_no_row() {
    let r = Rig::new(vec![plug(A, &[])]);
    let free = free_space(&r);
    let _h = r.up(&[A], &["main"]);
    free.store(100 << 20, std::sync::atomic::Ordering::SeqCst);
    wait_until("stopped for the disk", || {
        r.advance(2);
        !r.engine.plugin_stopped_panels().is_empty()
    });
    r.engine.plugin_set_on(A, false).unwrap();
    wait_until("no row", || r.engine.plugin_stopped_panels().is_empty());
}
