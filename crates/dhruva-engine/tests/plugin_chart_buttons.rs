// SPDX-License-Identifier: GPL-3.0-or-later
//! Buttons a plugin puts on the chart, rows a person picks from, and opening
//! and closing its own panels (weather flow design §4.2). A fake host plays
//! the plugin host.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::{
    ChartButton as ShownButton, PluginCode, PluginEvent, PluginHooks, PluginState, PluginTime,
};
use dhruva_engine::{Engine, EngineEvent, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(10);
const A: &str = "org.a";
const B: &str = "org.b";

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

fn command(name: &str, is_job: bool, takes_position: bool) -> CommandInfo {
    CommandInfo {
        name: name.into(),
        title: name.into(),
        effect: EffectClass::Computes,
        is_job,
        takes_position,
    }
}

fn offers() -> Offers {
    Offers {
        layers: vec![],
        panels: ["main", "second"]
            .into_iter()
            .map(|id| PanelInfo {
                id: id.into(),
                title: id.into(),
                menu: id == "main",
            })
            .collect(),
        commands: vec![
            command("compute", true, false),
            command("go-to", true, true),
            command("peek", false, false),
        ],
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

fn is_job_call(m: &ToHost) -> bool {
    matches!(
        m,
        ToHost::Call {
            call: Call::Job { .. },
            ..
        }
    )
}

struct Rig {
    time: PluginTime,
    _dir: TempDir,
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
        let clock = FakeClock::new();
        let time = PluginTime::test();
        let (launcher, hosts) = FakeLauncher::new();
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher));
        cfg.plugin_hooks = PluginHooks {
            time: Some(time.clone()),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            ..Default::default()
        };
        let engine = common::open(cfg);
        Rig {
            time,
            _dir: dir,
            hosts,
            engine,
            next_req: Mutex::new(1),
        }
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    fn strikes(&self, id: &str) -> usize {
        PluginStore::open(&self._dir.path().join("data"))
            .unwrap()
            .strikes(id)
            .len()
    }

    /// A host that has loaded each plugin, each with a panel `main` that
    /// has a button `go`.
    fn up(&self, ids: &[&str]) -> FakeHost {
        let h = self.hosts.recv_timeout(WAIT).expect("a host was launched");
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers(),
                compiled: None,
            });
        }
        for id in ids {
            wait_until(&format!("{id} running"), || {
                self.state(id) == Some(PluginState::Running)
            });
        }
        for id in ids {
            let tree = UiNode::new(
                "root",
                UiKind::Column,
                vec![UiNode::new(
                    "go",
                    UiKind::Button {
                        label: "Go".into(),
                        style: ButtonStyle::Primary,
                    },
                    vec![],
                )],
            );
            let r = self.ask(
                &h,
                id,
                Request::SetPanel {
                    panel: "main".into(),
                    tree,
                },
            );
            assert_eq!(r, Ok(Reply::Done));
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

    fn answer(&self, h: &FakeHost, n: u64) -> Result<Reply, HostError> {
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
        self.answer(h, n)
    }

    fn start(
        &self,
        h: &FakeHost,
        plugin: &str,
        name: &str,
        args: Vec<(String, Value)>,
    ) -> Result<Reply, HostError> {
        self.ask(
            h,
            plugin,
            Request::StartJob {
                name: name.into(),
                args,
            },
        )
    }

    /// The person presses `go`; the host gets the `on-ui` call.
    fn press(&self, h: &FakeHost, plugin: &str) -> CallId {
        self.engine
            .plugin_ui(plugin, "main", "go", UiAction::Press)
            .unwrap();
        let Some(ToHost::Call { id, .. }) =
            h.wait_for(WAIT, |m| is_ui(m) && plugin_of(m) == plugin)
        else {
            panic!("no ui call")
        };
        id
    }

    fn done(&self, h: &FakeHost, id: CallId) {
        h.send(&FromHost::CallDone {
            id,
            result: Ok(CallOutput::Done),
        });
    }
}

fn plugin_of(m: &ToHost) -> &str {
    match m {
        ToHost::Call { plugin, .. } => &plugin.0,
        _ => "",
    }
}

// ---------------------------------------------------------------- helpers

fn text(s: &str) -> Cell {
    Cell::Text(s.into())
}

fn button(id: &str, label: &str) -> ChartButton {
    ChartButton {
        id: id.into(),
        label: vec![text(label)],
        level: Level::Info,
        opens: None,
        outside_only: false,
    }
}

fn row(id: &str, title: &str) -> UiRow {
    UiRow {
        id: id.into(),
        title: title.into(),
        detail: vec![],
        value: None,
        level: Level::Info,
    }
}

fn rows_tree(rows: Vec<UiRow>) -> UiNode {
    UiNode::new(
        "list",
        UiKind::Rows {
            label: "Places".into(),
            rows,
            selected: None,
        },
        vec![],
    )
}

fn events(rx: &Receiver<EngineEvent>) -> Vec<PluginEvent> {
    rx.try_iter()
        .filter_map(|e| match e {
            EngineEvent::Plugins(p) => Some(p),
            _ => None,
        })
        .collect()
}

impl Rig {
    fn buttons(&self, h: &FakeHost, plugin: &str, b: Vec<ChartButton>) -> Result<Reply, HostError> {
        self.ask(h, plugin, Request::SetChartButtons(b))
    }

    fn shown(&self) -> Vec<(String, String)> {
        self.engine
            .plugin_chart_buttons()
            .into_iter()
            .map(|b| (b.plugin, b.id))
            .collect()
    }

    fn set_rows(&self, h: &FakeHost, rows: Vec<UiRow>) -> Result<Reply, HostError> {
        self.ask(
            h,
            A,
            Request::SetPanel {
                panel: "second".into(),
                tree: rows_tree(rows),
            },
        )
    }
}

fn ids(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect()
}

fn invalid(r: &Result<Reply, HostError>) -> bool {
    matches!(r, Err(HostError::InvalidInput(_)))
}

/// Publish a small pressure field over the protocol: a part and a commit.
fn publish(r: &Rig, h: &FakeHost, plugin: &str) -> String {
    let head = FieldHead {
        replaces: None,
        meta: FieldMeta {
            dataset: "test".into(),
            quantity: FieldQuantity::PressureMslPa,
            level: FieldLevel::Surface,
            part: 0,
            run_time_ms: 0,
            valid_times_ms: vec![0],
            source: "test model".into(),
        },
        area: Bbox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 10.0,
            east_deg: 10.0,
        },
        columns: 3,
        rows: 3,
    };
    let part = Request::FieldPart(FieldPart {
        upload: 0,
        seq: 0,
        head: Some(head),
        values_le: floats_to_le(&[1.0; 9]),
    });
    assert_eq!(r.ask(h, plugin, part), Ok(Reply::Done));
    let commit = Request::FieldCommit {
        upload: 0,
        parts: 1,
    };
    match r.ask(h, plugin, commit) {
        Ok(Reply::FieldId(id)) => id,
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------------------- buttons

#[test]
fn buttons_replace_the_last_list_and_go_when_the_plugin_stops() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B]);
    let rx = r.engine.subscribe();
    let mut b = button("one", "Har\u{7}bours");
    b.level = Level::Warning;
    b.opens = Some("second".into());
    b.outside_only = true;
    assert_eq!(
        r.buttons(&h, A, vec![b, button("two", "2")]),
        Ok(Reply::Done)
    );
    assert_eq!(r.buttons(&h, B, vec![button("b", "B")]), Ok(Reply::Done));
    assert_eq!(r.shown(), ids(&[(A, "one"), (A, "two"), (B, "b")]));
    assert_eq!(
        r.engine.plugin_chart_buttons()[0],
        ShownButton {
            plugin: A.into(),
            id: "one".into(),
            label: vec![text("Har bours")],
            level: Level::Warning,
            opens: Some("second".into()),
            outside_only: true,
        }
    );
    wait_until("told", || {
        events(&rx).contains(&PluginEvent::ChartButtonsChanged)
    });
    assert_eq!(
        r.buttons(&h, A, vec![button("three", "3")]),
        Ok(Reply::Done)
    );
    // At most ten events a second: the next comes when the time has passed.
    r.time.advance(Duration::from_millis(200));
    wait_until("told", || {
        events(&rx).contains(&PluginEvent::ChartButtonsChanged)
    });
    assert_eq!(r.shown(), ids(&[(A, "three"), (B, "b")]));

    r.time.advance(Duration::from_millis(200));
    r.engine.plugins_barrier();
    events(&rx);
    r.engine.plugin_set_on(A, false).unwrap();
    wait_until("A has no buttons", || r.shown() == ids(&[(B, "b")]));
    wait_until("told", || {
        events(&rx).contains(&PluginEvent::ChartButtonsChanged)
    });
}

#[test]
fn a_fourth_button_is_too_large_and_the_old_ones_stay() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let three: Vec<_> = ["a", "b", "c"].map(|i| button(i, i)).into();
    assert_eq!(r.buttons(&h, A, three.clone()), Ok(Reply::Done));
    let mut four = three;
    four.push(button("d", "d"));
    assert_eq!(r.buttons(&h, A, four), Err(HostError::TooLarge));
    let long = "x".repeat(MAX_BUTTON_CHARS + 1);
    assert_eq!(
        r.buttons(&h, A, vec![button("a", &long)]),
        Err(HostError::TooLarge)
    );
    assert_eq!(r.shown(), ids(&[(A, "a"), (A, "b"), (A, "c")]));
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn a_button_that_opens_an_unknown_panel_is_invalid_input() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let mut b = button("a", "A");
    b.opens = Some("nowhere".into());
    assert!(invalid(&r.buttons(&h, A, vec![b])));
    assert!(invalid(&r.buttons(&h, A, vec![button("", "A")])));
    assert!(invalid(&r.buttons(
        &h,
        A,
        vec![button("a", "A"), button("a", "again")]
    )));
    assert_eq!(r.shown(), vec![]);
}

#[test]
fn a_press_without_opens_reaches_on_ui_and_may_start_a_job() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let mut opener = button("open", "Open");
    opener.opens = Some("second".into());
    assert_eq!(
        r.buttons(&h, A, vec![button("get", "Get"), opener]),
        Ok(Reply::Done)
    );
    assert!(r.engine.plugin_press_chart_button(A, "gone").is_err());
    // The app opens the panel itself: the plugin hears nothing.
    r.engine.plugin_press_chart_button(A, "open").unwrap();
    r.engine.plugin_press_chart_button(A, "get").unwrap();
    let Some(ToHost::Call {
        id,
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
    assert_eq!(
        (panel.as_str(), node.as_str(), action),
        ("chart-buttons", "get", UiAction::Press)
    );
    let got = r.start(&h, A, "compute", vec![]);
    assert!(matches!(got, Ok(Reply::JobStarted { .. })), "{got:?}");
    r.done(&h, id);
    assert!(
        h.wait_for(WAIT, is_job_call).is_some(),
        "the job did not run"
    );
}

#[test]
fn a_plugin_may_not_offer_a_panel_named_chart_buttons() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.hosts.recv_timeout(WAIT).expect("a host was launched");
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    let mut o = offers();
    o.panels[0].id = "chart-buttons".into();
    h.send(&FromHost::Loaded {
        plugin,
        offers: o,
        compiled: None,
    });
    wait_until("A stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn open_and_close_panel_only_after_a_press() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let rx = r.engine.subscribe();
    let open = |p: &str| Request::OpenPanel(p.into());
    assert_eq!(r.ask(&h, A, open("second")), Err(HostError::NotAllowed));
    assert_eq!(
        r.ask(&h, A, Request::ClosePanel),
        Err(HostError::NotAllowed)
    );

    let ui = r.press(&h, A);
    assert!(invalid(&r.ask(&h, A, open("nowhere"))));
    assert_eq!(r.ask(&h, A, open("second")), Ok(Reply::Done));
    assert_eq!(r.ask(&h, A, Request::ClosePanel), Ok(Reply::Done));
    let got = r.start(&h, A, "compute", vec![]);
    assert!(matches!(got, Ok(Reply::JobStarted { .. })), "{got:?}");
    let seen = events(&rx);
    assert!(seen.contains(&PluginEvent::OpenPanel {
        plugin: A.into(),
        panel: "second".into()
    }));
    assert!(seen.contains(&PluginEvent::ClosePanel { plugin: A.into() }));
    r.done(&h, ui);

    // Not from a job either.
    assert!(h.wait_for(WAIT, is_job_call).is_some());
    assert_eq!(r.ask(&h, A, open("second")), Err(HostError::NotAllowed));
    assert_eq!(
        r.ask(&h, A, Request::ClosePanel),
        Err(HostError::NotAllowed)
    );
}

// ---------------------------------------------------------------- rows

#[test]
fn picking_a_row_sends_its_id() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let mut rows = vec![row("east", "East\u{7} port"), row("west", "West port")];
    rows[0].detail = vec![
        text("2 nm"),
        Cell::Age(Age {
            since_ms: 1_700_000_000_000,
            old_after_ms: Some(1),
        }),
    ];
    rows[0].value = Some(Cell::FieldHere(vec!["not-there-yet".into()]));
    assert_eq!(r.set_rows(&h, rows), Ok(Reply::Done));
    let tree = r.engine.plugin_panel(A, "second").unwrap();
    let UiKind::Rows { rows, .. } = tree.kind.clone() else {
        panic!("{tree:?}")
    };
    assert_eq!(rows[0].title, "East  port");
    // The order changes; the id still names the row.
    let swapped = vec![rows[1].clone(), rows[0].clone()];
    assert_eq!(r.set_rows(&h, swapped), Ok(Reply::Done));
    r.engine
        .plugin_ui(A, "second", "list", UiAction::PickRow("east".into()))
        .unwrap();
    let Some(ToHost::Call {
        call: Call::Ui { node, action, .. },
        ..
    }) = h.wait_for(WAIT, is_ui)
    else {
        panic!("no ui call")
    };
    assert_eq!(
        (node.as_str(), action),
        ("list", UiAction::PickRow("east".into()))
    );
}

#[test]
fn a_row_gone_since_is_ignored() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    assert_eq!(r.set_rows(&h, vec![row("east", "East")]), Ok(Reply::Done));
    r.engine
        .plugin_ui(A, "second", "list", UiAction::PickRow("west".into()))
        .expect("the tap and the new list crossed: not an error");
    // The next press the plugin gets is the next one a person makes.
    let _ui = r.press(&h, A);
}

#[test]
fn bad_ages_and_field_cells_are_invalid_input() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B]);
    let theirs = publish(&r, &h, B);
    let mine = publish(&r, &h, A);
    let cells = |c: Cell| {
        let mut x = row("a", "A");
        x.value = Some(c.clone());
        let mut b = button("a", "A");
        b.label = vec![c];
        (vec![x], vec![b])
    };
    let age = Cell::Age(Age {
        since_ms: -1,
        old_after_ms: None,
    });
    // A field of another plugin, without `fields-read`.
    let foreign = Cell::FieldHere(vec![mine.clone(), theirs]);
    for (cell, want) in [(age, "age"), (foreign, "foreign")] {
        let (rows, buttons) = cells(cell);
        let got = r.set_rows(&h, rows);
        assert!(invalid(&got), "{want}: {got:?}");
        let got = r.buttons(&h, A, buttons);
        assert!(invalid(&got), "{want}: {got:?}");
    }
    let (rows, buttons) = cells(Cell::FieldHere(vec![mine]));
    assert_eq!(r.set_rows(&h, rows), Ok(Reply::Done));
    assert_eq!(r.buttons(&h, A, buttons), Ok(Reply::Done));
}
