// SPDX-License-Identifier: GPL-3.0-or-later
//! A plugin says which of its fields the engine draws, and the person's one
//! switch for a plugin (weather flow design §4.2, §4.3). A fake host plays
//! the plugin host.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/layers_rig.rs"]
mod rig;

use dhruva_engine::plugins::field_render::FieldGap;
use dhruva_engine::plugins::jobs::JobView;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dhruva_core::{ColourMode, LatLon as Place};
use dhruva_engine::plugins::field_render::{FieldLook, FieldNumber};
use dhruva_engine::plugins::fields::{Budget, FieldStore};
use dhruva_engine::plugins::{PluginCode, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{Engine, PluginStore};
use dhruva_plugin_protocol::*;
use dhruva_s52::drawlist::{DrawItem, DrawList};
use fake_host::{FakeHost, FakeLauncher};
use rig::{A, B, FakeCode, PPM, WAIT, is_load, plug, wait_until};
use tempfile::TempDir;

const HOUR: i64 = 3_600_000;
/// The chart time of the tests: not "now".
const T0: i64 = 1_700_000_000_000;
const KN: f32 = 1852.0 / 3600.0;
/// z3, x4, y3: lon 0 to 45, lat 0 to 41.
const TILE: (u8, u32, u32) = (3, 4, 3);

fn offers() -> Offers {
    Offers {
        layers: vec![LayerInfo {
            id: "ring".into(),
            name: "Ring".into(),
        }],
        panels: vec![PanelInfo {
            id: "main".into(),
            title: "Main".into(),
            menu: true,
        }],
        commands: vec![CommandInfo {
            name: "get".into(),
            title: "Get".into(),
            effect: EffectClass::Computes,
            is_job: true,
            takes_position: false,
        }],
        settings_schema: None,
        wants: vec![],
    }
}

struct Rig {
    dir: TempDir,
    time: PluginTime,
    launcher: FakeLauncher,
    hosts: std::sync::mpsc::Receiver<FakeHost>,
    engine: Engine,
    next_req: std::cell::Cell<u64>,
    next_upload: std::cell::Cell<u32>,
}

impl Rig {
    fn new() -> Rig {
        Rig::with_b(&[])
    }

    /// B may read other plugins' fields.
    fn reader() -> Rig {
        Rig::with_b(&[Permission::FieldsRead])
    }

    fn with_b(granted: &[Permission]) -> Rig {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        {
            let store = PluginStore::open(&data).unwrap();
            let mut b = plug(B);
            b.granted = granted.to_vec();
            for p in [plug(A), b] {
                store.upsert(&p).unwrap();
            }
        }
        Rig::open(dir)
    }

    fn open(dir: TempDir) -> Rig {
        let clock = common::FakeClock::new();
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
        engine.plugin_set_tile_budget_ms(60_000);
        engine.set_chart_time(Some(T0 + HOUR));
        Rig {
            dir,
            time,
            launcher,
            hosts,
            engine,
            next_req: 1.into(),
            next_upload: 0.into(),
        }
    }

    /// Stop the engine and start another on the same folder.
    fn restart(self) -> Rig {
        let Rig { dir, engine, .. } = self;
        drop(engine);
        Rig::open(dir)
    }

    /// A host that has loaded both plugins.
    fn up(&self) -> FakeHost {
        let _ = &self.launcher;
        let h = self.hosts.recv_timeout(WAIT).expect("a host was launched");
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in 0..2 {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers(),
                compiled: None,
            });
        }
        for id in [A, B] {
            wait_until(&format!("{id} running"), || {
                self.engine
                    .plugin_states()
                    .iter()
                    .any(|(i, s)| i == id && *s == PluginState::Running)
            });
        }
        h
    }

    fn ask(&self, h: &FakeHost, plugin: &str, request: Request) -> Result<Reply, HostError> {
        let n = self.next_req.get() + 1;
        self.next_req.set(n);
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

    fn send_field(&self, h: &FakeHost, plugin: &str, f: Sent) -> String {
        let upload = self.next_upload.get();
        self.next_upload.set(upload + 1);
        let q = f.quantity;
        let mut values = Vec::new();
        for _ in 0..2 {
            for comp in 0..q.components() {
                let v = if comp == 0 { f.value } else { 0.0 };
                values.extend(std::iter::repeat_n(v, 21 * 21));
            }
        }
        let head = FieldHead {
            replaces: f.replaces,
            meta: FieldMeta {
                dataset: f.dataset.into(),
                quantity: q,
                level: FieldLevel::Surface,
                part: f.part,
                run_time_ms: f.run_ms,
                valid_times_ms: vec![T0 + f.hours.0 * HOUR, T0 + f.hours.1 * HOUR],
                source: f.source.into(),
            },
            area: f.area,
            columns: 21,
            rows: 21,
        };
        let part = Request::FieldPart(FieldPart {
            upload,
            seq: 0,
            head: Some(head),
            values_le: floats_to_le(&values),
        });
        assert_eq!(self.ask(h, plugin, part), Ok(Reply::Done));
        match self.ask(h, plugin, Request::FieldCommit { upload, parts: 1 }) {
            Ok(Reply::FieldId(id)) => id,
            other => panic!("{other:?}"),
        }
    }

    fn show(
        &self,
        h: &FakeHost,
        plugin: &str,
        fields: &[(&str, LookName)],
    ) -> Result<Reply, HostError> {
        let list = fields
            .iter()
            .map(|(id, look)| FieldShow {
                field: (*id).into(),
                look: *look,
            })
            .collect();
        self.ask(h, plugin, Request::FieldsShow(list))
    }

    /// The numbers drawn on the test tile by every layer that is on.
    fn drawn(&self) -> Vec<String> {
        let at = T0 + HOUR;
        let mut out = Vec::new();
        for l in self.engine.field_layers().into_iter().filter(|l| l.on) {
            let t = self
                .engine
                .field_tile(&l.id, TILE.0, TILE.1, TILE.2, PPM, ColourMode::Day, at)
                .expect("a tile call");
            if let Some(dhruva_engine::plugins::field_render::FieldTile::DrawList(b)) = t {
                for i in DrawList::decode(&b).expect("a draw list").items {
                    if let DrawItem::Text { text, .. } = i {
                        out.push(text);
                    }
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    fn listed(&self, h: &FakeHost, plugin: &str) -> Vec<String> {
        match self.ask(h, plugin, Request::FieldsList) {
            Ok(Reply::Fields(v)) => v.into_iter().map(|f| f.id).collect(),
            other => panic!("{other:?}"),
        }
    }

    /// A person presses `main`/`go`, and the plugin starts its job there.
    /// Returns when the job call has reached the plugin.
    fn job(&self, h: &FakeHost, plugin: &str) -> CallId {
        let tree = UiNode::new(
            "go",
            UiKind::Button {
                label: "Go".into(),
                style: ButtonStyle::Primary,
            },
            vec![],
        );
        let set = Request::SetPanel {
            panel: "main".into(),
            tree,
        };
        assert_eq!(self.ask(h, plugin, set), Ok(Reply::Done));
        self.engine
            .plugin_ui(plugin, "main", "go", UiAction::Press)
            .unwrap();
        let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, |m| {
            matches!(
                m,
                ToHost::Call {
                    call: Call::Ui { .. },
                    ..
                }
            )
        }) else {
            panic!("no ui call")
        };
        let start = Request::StartJob {
            name: "get".into(),
            args: vec![],
        };
        assert!(matches!(
            self.ask(h, plugin, start),
            Ok(Reply::JobStarted { .. })
        ));
        h.send(&FromHost::CallDone {
            id,
            result: Ok(CallOutput::Done),
        });
        let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, |m| {
            matches!(
                m,
                ToHost::Call {
                    call: Call::Job { .. },
                    ..
                }
            )
        }) else {
            panic!("the job did not run")
        };
        id
    }

    /// Ends the job call and returns the job as the app sees it.
    fn end_job(&self, h: &FakeHost, id: CallId) -> JobView {
        h.send(&FromHost::CallDone {
            id,
            result: Ok(CallOutput::Done),
        });
        let end = Instant::now() + WAIT;
        loop {
            let j = self.engine.plugin_jobs();
            if j.first().is_some_and(|j| !j.state.is_live()) {
                return j[0].clone();
            }
            assert!(Instant::now() < end, "the job did not end: {j:?}");
            std::thread::yield_now();
        }
    }
}

struct Sent {
    dataset: &'static str,
    quantity: FieldQuantity,
    part: u8,
    run_ms: i64,
    area: Bbox,
    value: f32,
    replaces: Option<String>,
    source: &'static str,
    /// The first and last step, in hours from `T0`.
    hours: (i64, i64),
}

fn bbox(south: f64, west: f64, north: f64, east: f64) -> Bbox {
    Bbox {
        south_deg: south,
        west_deg: west,
        north_deg: north,
        east_deg: east,
    }
}

/// A wind of `kn` knots over the test tile.
fn wind(dataset: &'static str, kn: f32) -> Sent {
    Sent {
        dataset,
        quantity: FieldQuantity::WindMps,
        part: 0,
        run_ms: T0,
        area: bbox(0.0, 0.0, 40.0, 45.0),
        value: kn * KN,
        replaces: None,
        source: "Model",
        hours: (0, 3),
    }
}

const NUMBERS: LookName = LookName::Numbers;

#[test]
fn only_fields_in_the_last_show_are_drawn() {
    let r = Rig::new();
    let h = r.up();
    let wind_id = r.send_field(&h, A, wind("a", 10.0));
    let mut p = wind("a", 100_000.0);
    p.quantity = FieldQuantity::PressureMslPa;
    p.value = 101_300.0;
    let pressure = r.send_field(&h, A, p);
    assert_eq!(r.drawn(), Vec::<String>::new(), "nobody asked yet");
    assert_eq!(r.engine.chart_time_steps(), Vec::<i64>::new());

    assert_eq!(r.show(&h, A, &[(&wind_id, NUMBERS)]), Ok(Reply::Done));
    assert_eq!(r.drawn(), ["10"]);
    assert_eq!(r.engine.chart_time_steps(), [T0, T0 + 3 * HOUR]);
    assert_eq!(r.show(&h, A, &[(&pressure, NUMBERS)]), Ok(Reply::Done));
    assert_eq!(r.drawn(), ["1013"]);
    assert_eq!(r.show(&h, A, &[]), Ok(Reply::Done));
    assert_eq!(r.drawn(), Vec::<String>::new());

    // The look asked for.
    assert_eq!(
        r.show(&h, A, &[(&wind_id, LookName::Barbs)]),
        Ok(Reply::Done)
    );
    let on: Vec<FieldLook> = r
        .engine
        .field_layers()
        .into_iter()
        .filter(|l| l.on)
        .map(|l| l.look)
        .collect();
    assert_eq!(on, [FieldLook::Barbs]);
}

#[test]
fn showing_what_cannot_be_shown_is_refused_and_the_list_stays() {
    let r = Rig::new();
    let h = r.up();
    let mine = r.send_field(&h, A, wind("a", 10.0));
    let theirs = r.send_field(&h, B, wind("b", 20.0));
    assert_eq!(r.show(&h, A, &[(&mine, NUMBERS)]), Ok(Reply::Done));
    let invalid = |r: Result<Reply, HostError>| matches!(r, Err(HostError::InvalidInput(_)));
    assert!(invalid(r.show(&h, A, &[(&theirs, NUMBERS)])));
    assert!(invalid(r.show(&h, A, &[("fld-999", NUMBERS)])));
    let mut p = wind("p", 0.0);
    p.quantity = FieldQuantity::PressureMslPa;
    let pressure = r.send_field(&h, A, p);
    assert!(invalid(r.show(&h, A, &[(&pressure, LookName::Barbs)])));
    let many = vec![(mine.as_str(), NUMBERS); MAX_SHOWN_FIELDS + 1];
    assert_eq!(r.show(&h, A, &many), Err(HostError::TooLarge));
    assert_eq!(r.drawn(), ["10"]);
    assert_eq!(r.engine.plugin_states().len(), 2, "nobody struck off");
}

#[test]
fn two_shown_runs_of_one_model_draw_the_newest_at_each_place() {
    let r = Rig::new();
    let h = r.up();
    // The old run covers the tile; the new one only its western half.
    let old = r.send_field(&h, A, wind("old", 10.0));
    let mut new = wind("new", 20.0);
    new.run_ms = T0 + HOUR;
    new.area = bbox(0.0, 0.0, 40.0, 20.0);
    let new = r.send_field(&h, A, new);
    assert_eq!(
        r.show(&h, A, &[(&old, NUMBERS), (&new, NUMBERS)]),
        Ok(Reply::Done)
    );
    assert_eq!(r.engine.field_layers().len(), 1, "one layer for both runs");
    assert_eq!(r.drawn(), ["10", "20"]);
}

#[test]
fn a_removed_field_leaves_and_a_replaced_one_stays() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    assert_eq!(r.show(&h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
    let mut again = wind("a", 30.0);
    again.run_ms = T0 + HOUR;
    again.replaces = Some(id.clone());
    assert_eq!(r.send_field(&h, A, again), id);
    assert_eq!(r.drawn(), ["30"]);
    assert_eq!(r.engine.shown_areas(A), [bbox(0.0, 0.0, 40.0, 45.0)]);
    assert_eq!(r.ask(&h, A, Request::FieldRemove(id)), Ok(Reply::Done));
    assert_eq!(r.drawn(), Vec::<String>::new());
    assert_eq!(r.engine.shown_areas(A), []);
}

#[test]
fn off_hides_fields_layers_and_buttons_and_lasts_a_restart() {
    let r = Rig::new();
    let h = r.up();
    let button = ChartButton {
        id: "b".into(),
        label: vec![Cell::Text("B".into())],
        level: Level::Info,
        opens: None,
        outside_only: false,
    };
    let ring = LayerData {
        layer: "ring".into(),
        features: vec![rig::dot(20.0, 20.0)],
        times: vec![],
    };
    let fill = |r: &Rig, h: &FakeHost| {
        let id = r.send_field(h, A, wind("a", 10.0));
        assert_eq!(r.show(h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
        let set = Request::SetChartButtons(vec![button.clone()]);
        assert_eq!(r.ask(h, A, set), Ok(Reply::Done));
        assert_eq!(
            r.ask(h, A, Request::SetLayer(ring.clone())),
            Ok(Reply::Done)
        );
    };
    let layer = |r: &Rig| {
        r.engine
            .plugin_layer_tile(A, "ring", TILE.0, TILE.1, TILE.2, PPM)
            .unwrap()
    };
    fill(&r, &h);
    assert!(r.engine.plugin_shown(A), "on until a person says");
    assert!(layer(&r).is_some());

    r.engine.set_plugin_shown(A, false).unwrap();
    assert!(!r.engine.plugin_shown(A));
    assert_eq!(r.drawn(), Vec::<String>::new());
    assert_eq!(r.engine.shown_areas(A), []);
    assert!(r.engine.plugin_chart_buttons().is_empty());
    assert!(layer(&r).is_none());
    assert!(r.engine.plugin_shown(B), "one switch a plugin");

    let r = r.restart();
    let h = r.up();
    fill(&r, &h);
    assert!(!r.engine.plugin_shown(A));
    assert_eq!(
        r.drawn(),
        Vec::<String>::new(),
        "a show does not turn it on"
    );
    assert!(r.engine.plugin_chart_buttons().is_empty());
    assert!(layer(&r).is_none());

    r.engine.set_plugin_shown(A, true).unwrap();
    assert_eq!(r.drawn(), ["10"]);
    assert_eq!(r.engine.plugin_chart_buttons().len(), 1);
    assert!(layer(&r).is_some());
    assert!(r.engine.set_plugin_shown("org.nobody", false).is_err());
}

#[test]
fn show_from_a_job_a_person_started_turns_it_on_again() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.engine.set_plugin_shown(A, false).unwrap();
    // From no call a person made (init or an event), and from a press.
    assert_eq!(r.show(&h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
    assert!(!r.engine.plugin_shown(A));
    r.job(&h, A);
    assert!(!r.engine.plugin_shown(A), "the job alone shows nothing");
    assert_eq!(r.show(&h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
    assert!(r.engine.plugin_shown(A));
    assert_eq!(r.drawn(), ["10"]);
}

/// The app takes the chip of such a job away by itself.
#[test]
fn a_job_says_whether_it_showed_fields() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    let job = r.job(&h, A);
    assert_eq!(r.show(&h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
    assert!(r.end_job(&h, job).showed);

    let job = r.job(&h, A);
    assert_eq!(r.show(&h, A, &[]), Ok(Reply::Done));
    assert!(!r.end_job(&h, job).showed, "it took everything off");
}

#[test]
fn shown_fields_are_listed_first() {
    let r = Rig::new();
    let h = r.up();
    let newer = |d, hours: i64| {
        let mut w = wind(d, 1.0);
        w.run_ms = T0 + hours * HOUR;
        w
    };
    let first = r.send_field(&h, A, newer("x", 0));
    let second = r.send_field(&h, A, newer("y", 2));
    let third = r.send_field(&h, A, newer("z", 1));
    assert_eq!(
        r.listed(&h, A),
        [&second, &third, &first].map(String::clone)
    );
    assert_eq!(r.show(&h, A, &[(&first, NUMBERS)]), Ok(Reply::Done));
    assert_eq!(
        r.listed(&h, A),
        [&first, &second, &third].map(String::clone)
    );
    // Off: newest first, shown or not.
    r.engine.set_plugin_shown(A, false).unwrap();
    assert_eq!(
        r.listed(&h, A),
        [&second, &third, &first].map(String::clone)
    );
}

#[test]
fn a_new_show_tells_readers_once() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    let rx = r.engine.subscribe();
    let told = |rx: &std::sync::mpsc::Receiver<dhruva_engine::EngineEvent>| {
        r.time.advance(Duration::from_secs(2));
        r.engine.plugins_barrier();
        std::thread::sleep(Duration::from_millis(50));
        rx.try_iter()
            .filter(|e| {
                matches!(
                    e,
                    dhruva_engine::EngineEvent::Plugins(
                        dhruva_engine::plugins::PluginEvent::FieldsChanged
                    )
                )
            })
            .count()
    };
    told(&rx);
    assert_eq!(r.show(&h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
    assert_eq!(told(&rx), 1);
    assert_eq!(r.show(&h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
    assert_eq!(told(&rx), 0, "the same list again");
}

#[test]
fn field_here_is_at_the_boat_or_mid_chart() {
    let r = Rig::new();
    let h = r.up();
    let mut east = wind("e", 10.0);
    east.area = bbox(0.0, 160.0, 20.0, 180.0);
    let east = r.send_field(&h, A, east);
    let mut west = wind("w", 20.0);
    west.part = 1;
    west.area = bbox(0.0, -180.0, 20.0, -160.0);
    let west = r.send_field(&h, A, west);
    let ids = vec![east.clone(), west.clone()];
    let at = |lat, lon| Place { lat, lon };
    let here = |boat, mid| {
        r.engine
            .field_here(A, &ids, boat, mid)
            .map(|v| match v.value {
                FieldNumber::Vector { u, v: north } => ((u.hypot(north) / KN).round(), v.at_boat),
                FieldNumber::Scalar(x) => (x, v.at_boat),
            })
    };
    assert_eq!(
        here(Some(at(10.0, 170.0)), at(10.0, -170.0)),
        Some((10.0, true))
    );
    assert_eq!(
        here(Some(at(10.0, 0.0)), at(10.0, -170.0)),
        Some((20.0, false))
    );
    assert_eq!(here(None, at(10.0, 190.0)), Some((20.0, false)), "over 180");
    assert_eq!(here(None, at(10.0, 0.0)), None);
    r.engine.set_chart_time(Some(T0 + 48 * HOUR));
    assert_eq!(here(None, at(10.0, 170.0)), None, "past the forecast");
}

#[test]
fn the_rest_of_a_shown_source_comes_before_a_newer_one() {
    let r = Rig::new();
    let h = r.up();
    let field = |dataset, quantity, source, hours: i64| {
        let mut f = wind(dataset, 1.0);
        f.quantity = quantity;
        f.source = source;
        f.run_ms = T0 + hours * HOUR;
        f
    };
    use FieldQuantity::{GustMps, WindMps};
    let gusts = r.send_field(&h, A, field("g", GustMps, "GFS", 0));
    let gfs = r.send_field(&h, A, field("g", WindMps, "GFS", 0));
    let ecmwf = r.send_field(&h, A, field("e", WindMps, "ECMWF", 3));
    // Another publisher's field of the same source is its own.
    let theirs = r.send_field(&h, B, field("t", WindMps, "GFS", 1));
    assert_eq!(r.show(&h, A, &[(&gusts, NUMBERS)]), Ok(Reply::Done));
    assert_eq!(r.listed(&h, A), [&gusts, &gfs, &ecmwf].map(String::clone));
    drop(theirs);
}

#[test]
fn shown_says_what_is_drawn() {
    let r = Rig::new();
    let h = r.up();
    let a = r.send_field(&h, A, wind("a", 1.0));
    let b = r.send_field(&h, A, wind("b", 2.0));
    let shown = |r: &Rig, h: &FakeHost| -> Vec<(String, bool)> {
        match r.ask(h, A, Request::FieldsList) {
            Ok(Reply::Fields(v)) => v.into_iter().map(|f| (f.id, f.shown)).collect(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(shown(&r, &h), [(a.clone(), false), (b.clone(), false)]);
    assert_eq!(r.show(&h, A, &[(&b, NUMBERS)]), Ok(Reply::Done));
    assert_eq!(shown(&r, &h), [(b.clone(), true), (a.clone(), false)]);
    r.engine.set_plugin_shown(A, false).unwrap();
    assert_eq!(shown(&r, &h), [(a, false), (b, false)]);
}

// Where the data ends (#228).

const HERE: (f64, f64) = (20.0, 20.0);

fn waves(dataset: &'static str) -> Sent {
    Sent {
        quantity: FieldQuantity::WaveHeightM,
        ..wind(dataset, 2.0)
    }
}

impl Rig {
    fn gaps(&self, hour: i64) -> Vec<FieldGap> {
        self.engine.field_gaps(HERE.0, HERE.1, T0 + hour * HOUR)
    }
}

fn gap(quantities: &[FieldQuantity], hour: i64, before: bool) -> FieldGap {
    FieldGap {
        plugin: A.into(),
        plugin_name: A.into(),
        quantities: quantities.to_vec(),
        edge_ms: T0 + hour * HOUR,
        before,
    }
}

#[test]
fn a_run_out_field_is_a_gap() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    assert!(r.gaps(5).is_empty(), "nothing is shown");
    r.show(&h, A, &[(&id, NUMBERS)]).unwrap();
    assert!(r.gaps(3).is_empty());
    assert_eq!(r.gaps(5), [gap(&[], 3, false)]);
}

#[test]
fn wind_ended_but_waves_go_on() {
    let r = Rig::new();
    let h = r.up();
    let w = r.send_field(&h, A, wind("a", 10.0));
    let v = r.send_field(
        &h,
        A,
        Sent {
            hours: (0, 9),
            ..waves("w")
        },
    );
    r.show(&h, A, &[(&w, NUMBERS), (&v, NUMBERS)]).unwrap();
    assert_eq!(r.gaps(5), [gap(&[FieldQuantity::WindMps], 3, false)]);
    assert_eq!(r.gaps(10), [gap(&[], 9, false)]);
}

#[test]
fn an_older_run_that_still_reaches_is_no_gap() {
    let r = Rig::new();
    let h = r.up();
    let old = r.send_field(
        &h,
        A,
        Sent {
            hours: (0, 9),
            ..wind("old", 10.0)
        },
    );
    let new = r.send_field(
        &h,
        A,
        Sent {
            run_ms: T0 + HOUR,
            ..wind("new", 12.0)
        },
    );
    r.show(&h, A, &[(&old, NUMBERS), (&new, NUMBERS)]).unwrap();
    assert!(r.gaps(5).is_empty(), "{:?}", r.gaps(5));
}

#[test]
fn the_area_at_the_place_counts() {
    let r = Rig::new();
    let h = r.up();
    let here = r.send_field(&h, A, wind("here", 10.0));
    let there = r.send_field(
        &h,
        A,
        Sent {
            area: bbox(-40.0, -45.0, 0.0, 0.0),
            hours: (0, 9),
            ..wind("there", 10.0)
        },
    );
    r.show(&h, A, &[(&here, NUMBERS), (&there, NUMBERS)])
        .unwrap();
    assert_eq!(r.gaps(5), [gap(&[], 3, false)]);
    // At a place with no field, all of them count.
    assert!(r.engine.field_gaps(60.0, 60.0, T0 + 5 * HOUR).is_empty());
}

#[test]
fn before_the_first_step() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.show(&h, A, &[(&id, NUMBERS)]).unwrap();
    assert_eq!(r.gaps(-2), [gap(&[], 0, true)]);
}

#[test]
fn a_switched_off_plugin_has_no_gap() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.show(&h, A, &[(&id, NUMBERS)]).unwrap();
    r.engine.set_plugin_shown(A, false).unwrap();
    assert!(r.gaps(5).is_empty());
}

/// "Outside all it shows" is about what has data at the chart time.
#[test]
fn shown_areas_are_those_with_data_at_the_chart_time() {
    let r = Rig::new();
    let h = r.up();
    let short = r.send_field(&h, A, wind("short", 10.0));
    let far = Sent {
        area: bbox(-40.0, -45.0, 0.0, 0.0),
        hours: (0, 9),
        ..wind("long", 10.0)
    };
    let long = r.send_field(&h, A, far);
    r.show(&h, A, &[(&short, NUMBERS), (&long, NUMBERS)])
        .unwrap();
    r.engine.set_chart_time(Some(T0 + HOUR));
    assert_eq!(r.engine.shown_areas(A).len(), 2);
    r.engine.set_chart_time(Some(T0 + 5 * HOUR));
    assert_eq!(r.engine.shown_areas(A), [bbox(-40.0, -45.0, 0.0, 0.0)]);
    // With none, it goes by place alone.
    r.engine.set_chart_time(Some(T0 + 20 * HOUR));
    assert_eq!(r.engine.shown_areas(A).len(), 2);
}

// ------------------------------------------- what a plugin draws, in view

fn line(points: &[(f64, f64)]) -> Feature {
    Feature {
        geometry: Geometry::Polyline {
            points: points.iter().map(|&(a, o)| rig::pt(a, o)).collect(),
            width_mm: 0.5,
            style: LineStyle::Solid,
            label: None,
        },
        ..rig::dot(0.0, 0.0)
    }
}

/// Plugin A's one layer is these features.
fn draws(r: &Rig, h: &FakeHost, features: Vec<Feature>, times: Vec<TimeRange>) {
    let set = Request::SetLayer(LayerData {
        layer: "ring".into(),
        features,
        times,
    });
    assert_eq!(r.ask(h, A, set), Ok(Reply::Done));
}

/// Whether anything of A touches the box (west, south, east, north).
fn in_view(r: &Rig, v: (f64, f64, f64, f64)) -> bool {
    r.engine.plugin_in_view(A, v.0, v.1, v.2, v.3)
}

/// England and Rhode Island: west, south, east, north.
const ENGLAND: (f64, f64, f64, f64) = (-6.0, 49.0, 2.0, 56.0);
const RHODE_ISLAND: (f64, f64, f64, f64) = (-72.0, 41.0, -71.0, 42.0);

#[test]
fn a_plugin_that_draws_nothing_is_always_in_view() {
    let r = Rig::new();
    let h = r.up();
    assert!(in_view(&r, RHODE_ISLAND));
    draws(&r, &h, vec![], vec![]);
    assert!(in_view(&r, RHODE_ISLAND), "an empty layer draws nothing");
    assert!(r.engine.plugin_in_view("org.none", 0.0, 0.0, 1.0, 1.0));
}

#[test]
fn layers_count_by_their_features_boxes() {
    let r = Rig::new();
    let h = r.up();
    draws(
        &r,
        &h,
        vec![rig::dot(50.0, -1.0), line(&[(50.0, -5.0), (55.0, 1.0)])],
        vec![],
    );
    assert!(in_view(&r, ENGLAND));
    assert!(!in_view(&r, RHODE_ISLAND));
    // A view inside the line's box counts, though the line itself passes by.
    assert!(in_view(&r, (-4.5, 54.0, -4.0, 54.5)));
    // Between the features and past them.
    assert!(!in_view(&r, (3.0, 49.0, 4.0, 56.0)));
    // Another turn of the world.
    assert!(in_view(&r, (354.0, 49.0, 362.0, 56.0)));
    assert!(in_view(&r, (-366.0, 49.0, -358.0, 56.0)));
    assert!(!in_view(&r, (288.0, 41.0, 289.0, 42.0)));
    // The whole world.
    assert!(in_view(&r, (-500.0, -90.0, 500.0, 90.0)));
    // Another plugin draws nothing.
    assert!(r.engine.plugin_in_view(B, -72.0, 41.0, -71.0, 42.0));
}

#[test]
fn the_box_round_all_of_a_layer_is_not_enough() {
    let r = Rig::new();
    let h = r.up();
    draws(
        &r,
        &h,
        vec![rig::dot(50.0, -1.0), rig::dot(-30.0, 100.0)],
        vec![],
    );
    assert!(!in_view(&r, (30.0, 10.0, 40.0, 20.0)));
    assert!(in_view(&r, (99.0, -31.0, 101.0, -29.0)));
}

#[test]
fn features_and_views_cross_the_date_line() {
    let r = Rig::new();
    let h = r.up();
    draws(&r, &h, vec![line(&[(10.0, 179.0), (11.0, -179.0)])], vec![]);
    for v in [
        (179.5, 9.0, 179.8, 12.0),
        (-179.8, 9.0, -179.5, 12.0),
        (170.0, 9.0, 190.0, 12.0),
        (-190.0, 9.0, -170.0, 12.0),
        // East under west: across the date line.
        (175.0, 9.0, -175.0, 12.0),
    ] {
        assert!(in_view(&r, v), "{v:?}");
    }
    // The line is two degrees wide, not the rest of the world.
    assert!(!in_view(&r, (-10.0, 9.0, 10.0, 12.0)));
    assert!(!in_view(&r, (170.0, 9.0, 178.0, 12.0)));
}

#[test]
fn a_time_or_a_layer_switched_off_does_not_hide_the_button() {
    let r = Rig::new();
    let h = r.up();
    // Shown long before the chart time.
    draws(
        &r,
        &h,
        vec![rig::dot(50.0, -1.0)],
        vec![TimeRange {
            from_ms: 0,
            to_ms: 1,
        }],
    );
    r.engine.set_plugin_layer(A, "ring", false, 1.0).unwrap();
    assert!(in_view(&r, ENGLAND));
    assert!(!in_view(&r, RHODE_ISLAND));
}

#[test]
fn fields_count_too() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    assert_eq!(r.show(&h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
    // The field is 0 to 45 E, 0 to 40 N.
    assert!(in_view(&r, (10.0, 10.0, 11.0, 11.0)));
    assert!(!in_view(&r, RHODE_ISLAND));
    // With a layer elsewhere, either will do.
    draws(&r, &h, vec![rig::dot(41.5, -71.5)], vec![]);
    assert!(in_view(&r, RHODE_ISLAND));
    assert!(in_view(&r, (10.0, 10.0, 11.0, 11.0)));
    assert!(!in_view(&r, ENGLAND));
}

#[test]
fn a_bad_view_hides_nothing() {
    let r = Rig::new();
    let h = r.up();
    draws(&r, &h, vec![rig::dot(50.0, -1.0)], vec![]);
    assert!(in_view(&r, (f64::NAN, 41.0, -71.0, 42.0)));
    assert!(in_view(&r, (-72.0, 41.0, f64::INFINITY, 42.0)));
    assert!(in_view(&r, (-72.0, 42.0, -71.0, 41.0)), "south over north");
}

// ------------------------------------ drawing that goes with a panel

impl Rig {
    fn set_main(&self, h: &FakeHost, plugin: &str, goes: bool) {
        let hints: &[(&str, &str)] = if goes {
            &[("on-chart", "while-open")]
        } else {
            &[]
        };
        self.set_hints(h, plugin, hints);
    }

    /// Plugin's `main` panel, with these hints on its root.
    fn set_hints(&self, h: &FakeHost, plugin: &str, hints: &[(&str, &str)]) {
        let mut tree = UiNode::new("root", UiKind::Column, vec![]);
        tree.hints = hints
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self.set_tree(h, plugin, tree);
    }

    fn set_tree(&self, h: &FakeHost, plugin: &str, tree: UiNode) {
        let set = Request::SetPanel {
            panel: "main".into(),
            tree,
        };
        assert_eq!(self.ask(h, plugin, set), Ok(Reply::Done));
    }

    /// The field and button events the app has had since the last call.
    fn told(&self, rx: &std::sync::mpsc::Receiver<dhruva_engine::EngineEvent>) -> (usize, usize) {
        use dhruva_engine::EngineEvent::Plugins;
        use dhruva_engine::plugins::PluginEvent as E;
        self.time.advance(Duration::from_secs(2));
        self.engine.plugins_barrier();
        std::thread::sleep(Duration::from_millis(50));
        let all: Vec<_> = rx.try_iter().collect();
        let count = |f: fn(&E) -> bool| {
            all.iter()
                .filter(|e| matches!(e, Plugins(p) if f(p)))
                .count()
        };
        (
            count(|e| matches!(e, E::FieldsChanged)),
            count(|e| matches!(e, E::ChartButtonsChanged)),
        )
    }
}

/// A shown wind and a chart button of A.
fn wind_and_button(r: &Rig, h: &FakeHost) {
    let id = r.send_field(h, A, wind("a", 10.0));
    assert_eq!(r.show(h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
    let set = Request::SetChartButtons(vec![ChartButton {
        id: "b".into(),
        label: vec![Cell::Text("B".into())],
        level: Level::Info,
        opens: None,
        outside_only: false,
    }]);
    assert_eq!(r.ask(h, A, set), Ok(Reply::Done));
}

#[test]
fn fields_and_buttons_with_the_hint_come_and_go_with_the_panel() {
    let r = Rig::new();
    let h = r.up();
    wind_and_button(&r, &h);
    r.set_main(&h, A, true);
    let closed = |r: &Rig| {
        assert_eq!(r.drawn(), Vec::<String>::new());
        assert_eq!(r.engine.shown_areas(A), []);
        assert!(r.engine.plugin_chart_buttons().is_empty());
        assert_eq!(r.engine.chart_time_steps(), Vec::<i64>::new());
    };
    closed(&r);
    let rx = r.engine.subscribe();
    r.told(&rx);
    r.engine.set_open_plugin_panel(Some(A));
    assert_eq!(r.drawn(), ["10"]);
    assert_eq!(r.engine.plugin_chart_buttons().len(), 1);
    assert_eq!(r.engine.chart_time_steps(), [T0, T0 + 3 * HOUR]);
    assert_eq!(r.told(&rx), (1, 1));
    r.engine.set_open_plugin_panel(None);
    closed(&r);
    assert_eq!(r.told(&rx), (1, 1));
    r.engine.set_open_plugin_panel(None);
    assert_eq!(r.told(&rx), (0, 0));
}

/// The box to fit a layer into view: only while the layer is drawn.
#[test]
fn a_layer_that_goes_with_the_panel_has_bounds_only_while_it_is_open() {
    let r = Rig::new();
    let h = r.up();
    r.set_main(&h, A, true);
    draws(&r, &h, vec![rig::dot(1.0, 2.0)], vec![]);
    assert_eq!(r.engine.plugin_layer_bounds(A, "ring"), None);
    r.engine.set_open_plugin_panel(Some(A));
    assert!(r.engine.plugin_layer_bounds(A, "ring").is_some());
    r.engine.set_open_plugin_panel(None);
    assert_eq!(r.engine.plugin_layer_bounds(A, "ring"), None);
}

#[test]
fn without_the_hint_fields_and_buttons_ignore_the_panel() {
    let r = Rig::new();
    let h = r.up();
    wind_and_button(&r, &h);
    r.set_main(&h, A, false);
    let rx = r.engine.subscribe();
    r.told(&rx);
    for open in [Some(A), Some(B), None] {
        r.engine.set_open_plugin_panel(open);
        assert_eq!(r.drawn(), ["10"]);
        assert_eq!(r.engine.plugin_chart_buttons().len(), 1);
    }
    assert_eq!(r.told(&rx), (0, 0));
}

/// A job turns on only the person's own switch, and only for a plugin that
/// has one.
#[test]
fn a_job_does_not_turn_on_the_switch_of_one_that_goes_with_its_panel() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.engine.set_plugin_shown(A, false).unwrap();
    r.job(&h, A);
    r.set_main(&h, A, true);
    assert_eq!(r.show(&h, A, &[(&id, NUMBERS)]), Ok(Reply::Done));
    assert_eq!(r.drawn(), Vec::<String>::new(), "closed");
    r.set_main(&h, A, false);
    assert!(!r.engine.plugin_shown(A));
}

// ------------------------------- another's fields, and a panel's own alone

const MINE: &[(&str, &str)] = &[("fields", "mine")];

/// A run of wind an hour newer than `wind`'s, from the same source.
fn newer(dataset: &'static str, kn: f32) -> Sent {
    Sent {
        run_ms: T0 + HOUR,
        ..wind(dataset, kn)
    }
}

fn chart_button(id: &str, level: Level) -> ChartButton {
    ChartButton {
        id: id.into(),
        label: vec![Cell::Text("B".into())],
        level,
        opens: None,
        outside_only: false,
    }
}

impl Rig {
    fn buttons(&self, h: &FakeHost, plugin: &str, ids: &[(&str, Level)]) {
        let list = ids.iter().map(|&(id, l)| chart_button(id, l)).collect();
        let set = Request::SetChartButtons(list);
        assert_eq!(self.ask(h, plugin, set), Ok(Reply::Done));
    }

    fn button_ids(&self) -> Vec<String> {
        self.engine
            .plugin_chart_buttons()
            .into_iter()
            .map(|b| format!("{}/{}", b.plugin, b.id))
            .collect()
    }

    fn open_panel(&self, plugin: Option<&str>) {
        self.engine.set_open_plugin_panel(plugin);
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn anothers_field_needs_the_permission_to_read_it() {
    let r = Rig::new();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    assert_eq!(
        r.show(&h, B, &[(&id, NUMBERS)]),
        Err(HostError::InvalidInput("no such field of yours".into()))
    );
    assert_eq!(r.drawn(), Vec::<String>::new());
}

#[test]
fn a_reader_shows_anothers_field() {
    let r = Rig::reader();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    assert_eq!(
        r.show(&h, B, &[(&id, LookName::Isolines)]),
        Err(HostError::InvalidInput(
            "that look does not fit the field".into()
        ))
    );
    assert_eq!(r.show(&h, B, &[(&id, NUMBERS)]), Ok(Reply::Done));
    assert_eq!(r.drawn(), ["10"]);
    // `shown` follows what is drawn.
    match r.ask(&h, A, Request::FieldsList) {
        Ok(Reply::Fields(v)) => assert!(v[0].shown),
        other => panic!("{other:?}"),
    }
    // Switched off, B draws it no more.
    r.engine.set_plugin_shown(B, false).unwrap();
    assert_eq!(r.drawn(), Vec::<String>::new());
}

#[test]
fn a_panel_alone_draws_only_what_its_plugin_shows() {
    let r = Rig::reader();
    let h = r.up();
    let old = r.send_field(&h, A, wind("old", 10.0));
    let new = r.send_field(&h, A, newer("new", 12.0));
    r.show(&h, A, &[(&new, NUMBERS)]).unwrap();
    r.show(&h, B, &[(&old, NUMBERS)]).unwrap();
    r.set_hints(&h, B, MINE);
    assert_eq!(r.drawn(), ["12"]);
    let shown_by = |r: &Rig| {
        let on = r.engine.field_layers().into_iter().find(|l| l.on);
        on.and_then(|l| l.shown_by)
    };
    assert_eq!(shown_by(&r).as_deref(), Some(A));
    r.open_panel(Some(B));
    assert_eq!(r.drawn(), ["10"]);
    // The line round the data asks for the areas of the one that shows it.
    assert_eq!(shown_by(&r).as_deref(), Some(B));
    assert_eq!(r.engine.shown_areas(B).len(), 1);
    r.open_panel(Some(A));
    assert_eq!(r.drawn(), ["12"]);
    r.open_panel(Some(B));
    assert_eq!(r.drawn(), ["10"]);
    r.open_panel(None);
    assert_eq!(r.drawn(), ["12"]);
}

#[test]
fn a_panel_alone_with_an_empty_list_draws_no_field() {
    let r = Rig::reader();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.show(&h, A, &[(&id, NUMBERS)]).unwrap();
    r.set_hints(&h, B, MINE);
    assert_eq!(r.drawn(), ["10"]);
    r.open_panel(Some(B));
    assert_eq!(r.drawn(), Vec::<String>::new());
    assert_eq!(r.engine.chart_time_steps(), Vec::<i64>::new());
    assert!(r.engine.field_layers().iter().all(|l| !l.on));
    r.open_panel(None);
    assert_eq!(r.drawn(), ["10"]);
}

#[test]
fn a_panel_alone_whose_field_is_gone_shows_no_other() {
    let r = Rig::reader();
    let h = r.up();
    let old = r.send_field(&h, A, wind("old", 10.0));
    let new = r.send_field(&h, A, newer("new", 12.0));
    r.show(&h, A, &[(&new, NUMBERS)]).unwrap();
    r.show(&h, B, &[(&old, NUMBERS)]).unwrap();
    r.set_hints(&h, B, MINE);
    r.open_panel(Some(B));
    let remove = Request::FieldRemove(old);
    assert_eq!(r.ask(&h, A, remove), Ok(Reply::Done));
    assert_eq!(r.drawn(), Vec::<String>::new());
    r.open_panel(None);
    assert_eq!(r.drawn(), ["12"]);
}

#[test]
fn a_panel_alone_keeps_back_others_buttons_but_not_warnings() {
    let r = Rig::reader();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.show(&h, A, &[(&id, NUMBERS)]).unwrap();
    r.buttons(&h, A, &[("info", Level::Info), ("warn", Level::Warning)]);
    r.buttons(&h, B, &[("mine", Level::Info)]);
    r.set_hints(&h, B, MINE);
    let all = ids(&["org.a/info", "org.a/warn", "org.b/mine"]);
    assert_eq!(r.button_ids(), all);
    r.open_panel(Some(B));
    assert_eq!(r.button_ids(), ids(&["org.a/warn", "org.b/mine"]));
    // A press that was on its way is taken, as for one switched off.
    assert!(r.engine.plugin_press_chart_button(A, "info").is_ok());
    // One that shows nothing keeps its buttons.
    r.show(&h, A, &[]).unwrap();
    assert_eq!(r.button_ids(), all);
    r.show(&h, A, &[(&id, NUMBERS)]).unwrap();
    assert_eq!(r.button_ids(), ids(&["org.a/warn", "org.b/mine"]));
    r.open_panel(None);
    assert_eq!(r.button_ids(), all);
}

#[test]
fn the_app_is_told_when_a_panel_alone_changes_the_chart_and_only_then() {
    let r = Rig::reader();
    let h = r.up();
    let rx = r.engine.subscribe();
    r.set_hints(&h, B, MINE);
    r.told(&rx);
    // Nothing anywhere to keep back.
    r.open_panel(Some(B));
    assert_eq!(r.told(&rx), (0, 0));
    r.open_panel(None);
    assert_eq!(r.told(&rx), (0, 0));

    wind_and_button(&r, &h);
    r.told(&rx);
    r.open_panel(Some(B));
    assert_eq!(r.told(&rx), (1, 1));
    assert_eq!(r.drawn(), Vec::<String>::new());
    assert!(r.button_ids().is_empty());
    r.open_panel(Some(B));
    r.set_hints(&h, B, MINE);
    assert_eq!(r.told(&rx), (0, 0));
    // A shows nothing now: its button comes back.
    r.show(&h, A, &[]).unwrap();
    assert_eq!(r.told(&rx).1, 1);
    assert_eq!(r.button_ids(), ids(&["org.a/b"]));
    r.open_panel(None);
    assert_eq!(r.told(&rx), (0, 0));
}

#[test]
fn the_hint_leaves_with_a_newer_tree() {
    let r = Rig::reader();
    let h = r.up();
    wind_and_button(&r, &h);
    let rx = r.engine.subscribe();
    r.open_panel(Some(B));
    r.told(&rx);
    r.set_hints(&h, B, MINE);
    assert_eq!(r.told(&rx), (1, 1));
    assert_eq!(r.drawn(), Vec::<String>::new());
    r.set_hints(&h, B, &[]);
    assert_eq!(r.told(&rx), (1, 1));
    assert_eq!(r.drawn(), ["10"]);
    assert_eq!(r.button_ids(), ids(&["org.a/b"]));
}

#[test]
fn a_panel_alone_draws_a_field_its_publisher_switched_off() {
    let r = Rig::reader();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.show(&h, A, &[(&id, NUMBERS)]).unwrap();
    r.show(&h, B, &[(&id, NUMBERS)]).unwrap();
    r.engine.set_plugin_shown(A, false).unwrap();
    assert_eq!(r.drawn(), ["10"], "B shows it too");
    r.set_hints(&h, B, MINE);
    r.open_panel(Some(B));
    assert_eq!(r.drawn(), ["10"]);
    r.open_panel(None);
    assert!(!r.engine.plugin_shown(A), "nobody's switch is changed");
}

#[test]
fn a_reader_that_goes_with_its_panel_adds_the_field_only_while_open() {
    let r = Rig::reader();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.set_main(&h, B, true);
    r.show(&h, B, &[(&id, NUMBERS)]).unwrap();
    assert_eq!(r.drawn(), Vec::<String>::new());
    r.open_panel(Some(B));
    assert_eq!(r.drawn(), ["10"]);
    r.open_panel(None);
    assert_eq!(r.drawn(), Vec::<String>::new());
}

#[test]
fn a_panel_alone_that_is_switched_off_or_removed_leaves_the_others_as_before() {
    for uninstall in [false, true] {
        let r = Rig::reader();
        let h = r.up();
        wind_and_button(&r, &h);
        r.set_hints(&h, B, MINE);
        r.open_panel(Some(B));
        assert_eq!(r.drawn(), Vec::<String>::new());
        let rx = r.engine.subscribe();
        r.told(&rx);
        if uninstall {
            r.engine.plugin_remove(B).unwrap();
        } else {
            r.engine.plugin_set_on(B, false).unwrap();
        }
        let (fields, buttons) = r.told(&rx);
        assert!(fields >= 1 && buttons >= 1, "{fields} {buttons}");
        assert_eq!(r.drawn(), ["10"]);
        assert_eq!(r.button_ids(), ids(&["org.a/b"]));
    }
}

#[test]
fn gaps_and_shown_areas_name_the_plugin_that_shows() {
    let r = Rig::reader();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.show(&h, B, &[(&id, NUMBERS)]).unwrap();
    assert_eq!(r.engine.shown_areas(A), []);
    assert_eq!(r.engine.shown_areas(B), [bbox(0.0, 0.0, 40.0, 45.0)]);
    let b_gap = FieldGap {
        plugin: B.into(),
        plugin_name: B.into(),
        ..gap(&[], 3, false)
    };
    assert_eq!(r.gaps(5), std::slice::from_ref(&b_gap));
    // The publisher's own look is used first.
    r.show(&h, A, &[(&id, NUMBERS)]).unwrap();
    assert_eq!(r.gaps(5), [gap(&[], 3, false)]);
    // A panel alone is the only one that shows.
    r.set_hints(&h, B, MINE);
    r.open_panel(Some(B));
    assert_eq!(r.gaps(5), [b_gap]);
}

#[test]
fn the_hint_below_the_root_does_nothing() {
    let r = Rig::reader();
    let h = r.up();
    let id = r.send_field(&h, A, wind("a", 10.0));
    r.show(&h, A, &[(&id, NUMBERS)]).unwrap();
    let mut child = UiNode::new("child", UiKind::Column, vec![]);
    child.hints = vec![("fields".into(), "mine".into())];
    r.set_tree(&h, B, UiNode::new("root", UiKind::Column, vec![child]));
    r.open_panel(Some(B));
    assert_eq!(r.drawn(), ["10"]);
}

#[test]
fn a_dataset_another_plugin_shows_is_kept() {
    let dir = TempDir::new().unwrap();
    let store = FieldStore::new(dir.path().join("f"), Budget::platform());
    let meta = FieldMeta {
        dataset: "d".into(),
        quantity: FieldQuantity::WindMps,
        level: FieldLevel::Surface,
        part: 0,
        run_time_ms: T0,
        valid_times_ms: vec![T0],
        source: "Model".into(),
    };
    let grid = Grid {
        area: bbox(0.0, 0.0, 1.0, 1.0),
        columns: 2,
        rows: 2,
        values: vec![0.0; 8],
    };
    let id = store.publish(A, meta, vec![grid]).unwrap();
    store.show(B, &[(id, FieldLook::Numbers)], true).unwrap();
    assert_eq!(store.pinned_datasets(), [(A.to_string(), "d".to_string())]);
}
