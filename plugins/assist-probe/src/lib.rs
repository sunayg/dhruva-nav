// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: the tools a plugin may offer to AI apps.
//!
//! - `echo`: gives its arguments back. `{"bytes": n}` answers n bytes of
//!   JSON, `{"raw": text}` answers the text as it is, `{"tracks": true}` says
//!   what reading the saved tracks got.
//! - `slow`: a job that takes `{"ms": n}` and checks for cancel. With
//!   `"write": true` it writes a file after the wait.
//! - `stubborn`: a job that never ends and never checks.
//! - `touch`: tries everything a run may not do, and says what each try got.
//! - `field`: reads a saved forecast.
//! - `get`: uses the internet: gets `{"url": ...}`, saves the body (a number)
//!   as a forecast and publishes it. `{"try": true}` instead tries to
//!   propose, to open the file picker and to send a notice. `{"stuck": true}`
//!   never ends and `{"crash": true}` crashes. When asked (`ask-person`),
//!   `{"say": text}` is the line.
//!
//! With a saved file `fetch-too`, `init` and each event also try the
//! internet and save what they got in `tried-init` and `tried-event`.
//!
//! A press of `go` while it has a file `reach` tries to use the internet, to
//! open the file picker and to propose, and logs what each try got.
//!
//! As the Weather plugin does, it publishes one saved forecast at `init` and
//! the others on later events.

use std::cell::RefCell;
use std::time::Duration;

use dhruva_plugin_sdk::prelude::*;
use fields::{Bbox, FieldLevel, FieldMeta, FieldQuantity, Grid};

const PREFIX: &str = "forecast-";
const AREA: Bbox = Bbox {
    south_deg: 0.0,
    west_deg: 0.0,
    north_deg: 1.0,
    east_deg: 1.0,
};

thread_local! {
    /// Saved forecasts not published yet.
    static WAITING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

struct AssistProbe;

fn meta(name: &str) -> FieldMeta {
    FieldMeta {
        dataset: name.to_string(),
        quantity: FieldQuantity::PressureMslPa,
        level: FieldLevel::HeightM(10.0),
        part: 0,
        run_time_ms: 0,
        valid_times_ms: vec![0],
        source: "assist-probe".to_string(),
    }
}

fn grid(v: f32) -> Grid {
    Grid {
        area: AREA,
        columns: 2,
        rows: 2,
        values: vec![v; 4],
    }
}

/// Publishes the forecast saved in `name` (a number), or replaces it.
fn publish(name: &str) -> Result<(), String> {
    let bytes = storage::read(name, 0, 64).map_err(|e| format!("{e:?}"))?;
    let value: f32 = String::from_utf8_lossy(&bytes)
        .trim()
        .parse()
        .map_err(|_| format!("{name} holds no number"))?;
    let old = fields::list_fields()
        .map_err(|e| format!("{e:?}"))?
        .into_iter()
        .find(|f| f.meta.dataset == name);
    match old {
        Some(f) => fields::replace(&f.id, &meta(name), &[grid(value)]),
        None => fields::publish(&meta(name), &[grid(value)]).map(|_| ()),
    }
    .map_err(|e| format!("{e:?}"))
}

fn publish_next() {
    let Some(name) = WAITING.with(|w| w.borrow_mut().pop()) else {
        return;
    };
    if let Err(text) = publish(&name) {
        log::log(&LogLine {
            level: LogLevel::Warn,
            text,
        });
    }
}

/// For the test that no run of this plugin opens a network socket.
fn try_the_internet(into: &str) {
    let saved = storage::list().unwrap_or_default();
    if !saved.iter().any(|f| f.name == "fetch-too") {
        return;
    }
    let got = match net::fetch(&FetchRequest {
        method: HttpMethod::Get,
        url: "https://tiles.example.org/touch".to_string(),
        headers: Vec::new(),
        body: Vec::new(),
        to_file: None,
    }) {
        Ok(_) => "ok".to_string(),
        Err(e) => format!("{e:?}"),
    };
    let _ = storage::write(into, 0, got.as_bytes());
}

fn node(id: &str, kind: UiKind, child_count: u32) -> UiFlatNode {
    UiFlatNode {
        id: id.to_string(),
        kind,
        child_count,
        off: None,
        hints: Vec::new(),
    }
}

/// A line of text and two buttons: `go` rewrites the line, `work` starts the
/// job of that name, as a person's press would.
fn panel(text: &str) -> Vec<UiFlatNode> {
    let button = |id: &str| {
        let kind = UiKind::Button(UiButton {
            label: id.to_string(),
            style: ButtonStyle::Normal,
        });
        node(id, kind, 0)
    };
    let line = UiKind::Text(UiText {
        text: text.to_string(),
        style: TextStyle::Body,
    });
    vec![
        node("root", UiKind::Column, 3),
        node("t", line, 0),
        button("go"),
        button("work"),
    ]
}

fn dot(lat_deg: f64) -> LayerData {
    LayerData {
        layer: "probe".to_string(),
        features: vec![Feature {
            id: Some("dot".to_string()),
            details: None,
            role: ColourRole::Primary,
            geometry: Geometry::Point(PointGeometry {
                at: LatLon {
                    lat_deg,
                    lon_deg: 0.0,
                },
                symbol: Symbol::Plugin(PluginSymbol::Dot),
                rotation_deg: 0.0,
                label: None,
            }),
        }],
    }
}

impl Guest for AssistProbe {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        let mut saved: Vec<String> = storage::list()
            .unwrap_or_default()
            .into_iter()
            .map(|f| f.name)
            .filter(|n| n.starts_with(PREFIX))
            .collect();
        // `publish_next` takes from the end: the first name goes first.
        saved.sort_by(|a, b| b.cmp(a));
        WAITING.with(|w| *w.borrow_mut() = saved);
        publish_next();
        try_the_internet("tried-init");
        let _ = layers::set_layer(&dot(0.0));
        let _ = ui::set_panel("main", &panel("ready"));
        let command = |name: &str, effect, is_job| CommandInfo {
            name: name.to_string(),
            title: name.to_string(),
            effect,
            is_job,
            takes_position: false,
        };
        Ok(Offers {
            layers: vec![LayerInfo {
                id: "probe".to_string(),
                name: "Probe".to_string(),
            }],
            panels: vec![PanelInfo {
                id: "main".to_string(),
                title: "Probe".to_string(),
            }],
            commands: vec![
                command("work", EffectClass::Computes, true),
                command("wipe", EffectClass::Computes, false),
            ],
            wants: vec![EventKind::Fix, EventKind::ColourMode],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {
        publish_next();
        try_the_internet("tried-event");
    }

    fn on_ui(_panel: String, node: String, _action: UiAction) {
        if node == "work" {
            let _ = jobs::start("work", &[]);
        } else if storage::list().is_ok_and(|l| l.iter().any(|f| f.name == "reach")) {
            log::log(&LogLine {
                level: LogLevel::Info,
                text: format!("reach {}", reach()),
            });
        } else {
            let _ = ui::set_panel("main", &panel("pressed"));
        }
    }

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Ok(Value::Text(name))
    }

    fn run_job(_job: u64, name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Ok(Value::Text(name))
    }
}

fn tool(name: &str, description: &str, schema: &str, is_job: bool) -> AssistTool {
    AssistTool {
        name: name.to_string(),
        description: description.to_string(),
        input_schema: schema.to_string(),
        is_job,
        uses_network: false,
    }
}

fn tried<T>(r: Result<T, HostError>) -> serde_json::Value {
    match r {
        Ok(_) => "ok".into(),
        Err(HostError::NotAllowed) => "NotAllowed".into(),
        Err(e) => format!("{e:?}").into(),
    }
}

/// Everything a run may not do (reading is not tried here).
fn touch() -> serde_json::Value {
    let at = LatLon {
        lat_deg: 0.5,
        lon_deg: 0.5,
    };
    let first = fields::list_fields()
        .ok()
        .and_then(|l| l.into_iter().next())
        .map_or_else(|| "field-1".to_string(), |f| f.id);
    let timed = timed_layers::TimedLayerData {
        layer: "probe".to_string(),
        features: Vec::new(),
    };
    let fetch = FetchRequest {
        method: HttpMethod::Get,
        url: "https://example.org/touch".to_string(),
        headers: Vec::new(),
        body: Vec::new(),
        to_file: None,
    };
    let stops = [at, LatLon { lat_deg: 0.6, ..at }].map(|at| route_drafts::RoutePoint {
        at,
        name: None,
        note: None,
        eta_ms: None,
    });
    let mark = MarkData {
        id: String::new(),
        name: "Touch".to_string(),
        at,
    };
    serde_json::json!({
        "fetch": tried(net::fetch(&fetch)),
        "storage_write": tried(storage::write("touch", 0, b"x")),
        "storage_set_size": tried(storage::set_size("touch", 0)),
        "storage_rename": tried(storage::rename("touch", "touched")),
        "storage_remove": tried(storage::remove("touched")),
        "field_publish": tried(fields::publish(&meta("touch"), &[grid(1.0)])),
        "field_replace": tried(fields::replace(&first, &meta("touch"), &[grid(2.0)])),
        "field_remove": tried(fields::remove(&first)),
        "field_remove_dataset": tried(fields::remove_dataset("touch")),
        "set_layer": tried(layers::set_layer(&dot(0.5))),
        "set_timed_layer": tried(timed_layers::set_timed_layer(&timed)),
        "remove_layer": tried(layers::remove_layer("probe")),
        "set_panel": tried(ui::set_panel("main", &panel("touched"))),
        "update_node": tried(ui::update_node("main", &panel("touched")[1..2])),
        "notice": tried(notices::raise(&Notice {
            title: "Touch".to_string(),
            text: "Touched".to_string(),
            level: Level::Info,
            sound: false,
        })),
        "propose": tried(drafts::propose(&DraftProposal {
            data: ProposedData::NewMarks(vec![mark]),
            note: None,
        })),
        "propose_route": tried(route_drafts::propose_route("Touch", &stops, None)),
        "start_job": tried(jobs::start("work", &[])),
        "pick_file": tried(files::pick_file("Touch", &[])),
    })
}

fn field() -> Result<serde_json::Value, String> {
    let list = fields::list_fields().map_err(|e| format!("{e:?}"))?;
    let Some(f) = list.first() else {
        return Ok(serde_json::json!({ "fields": 0 }));
    };
    let at = LatLon {
        lat_deg: 0.5,
        lon_deg: 0.5,
    };
    let v = fields::sample(std::slice::from_ref(&f.id), &[at], 0).map_err(|e| format!("{e:?}"))?;
    Ok(serde_json::json!({
        "fields": list.len(),
        "dataset": f.meta.dataset,
        "source": f.meta.source,
        "run_time_ms": f.meta.run_time_ms,
        "value": v.first().and_then(|v| v.first()),
    }))
}

/// What the plugin itself, outside any run, asks of the world and a person.
fn reach() -> serde_json::Value {
    let fetch = FetchRequest {
        method: HttpMethod::Get,
        url: "https://nowhere.invalid/reach".to_string(),
        headers: Vec::new(),
        body: Vec::new(),
        to_file: None,
    };
    let mark = MarkData {
        id: String::new(),
        name: "Reach".to_string(),
        at: LatLon {
            lat_deg: 0.5,
            lon_deg: 0.5,
        },
    };
    serde_json::json!({
        "fetch": tried(net::fetch(&fetch)),
        "pick_file": tried(files::pick_file("Reach", &[])),
        "propose": tried(drafts::propose(&DraftProposal {
            data: ProposedData::NewMarks(vec![mark]),
            note: None,
        })),
    })
}

/// What an approved run may still not do, and one thing it may.
fn after_a_yes() -> serde_json::Value {
    let mark = MarkData {
        id: String::new(),
        name: "Got".to_string(),
        at: LatLon {
            lat_deg: 0.5,
            lon_deg: 0.5,
        },
    };
    serde_json::json!({
        "propose": tried(drafts::propose(&DraftProposal {
            data: ProposedData::NewMarks(vec![mark]),
            note: None,
        })),
        "pick_file": tried(files::pick_file("Got", &[])),
        "notice": tried(notices::raise(&Notice {
            title: "Got".to_string(),
            text: "A forecast".to_string(),
            level: Level::Info,
            sound: false,
        })),
    })
}

fn get(url: &str) -> Result<serde_json::Value, String> {
    let r = net::fetch(&FetchRequest {
        method: HttpMethod::Get,
        url: url.to_string(),
        headers: Vec::new(),
        body: Vec::new(),
        to_file: None,
    })
    .map_err(|e| format!("{e:?}"))?;
    if r.status != 200 {
        return Err(format!("the server answered {}", r.status));
    }
    let name = format!("{PREFIX}got");
    storage::write(&name, 0, &r.body).map_err(|e| format!("{e:?}"))?;
    storage::set_size(&name, r.body.len() as u64).map_err(|e| format!("{e:?}"))?;
    publish(&name)?;
    Ok(serde_json::json!({ "status": r.status, "saved": name }))
}

fn sleep_checking(job: u64, ms: u64) -> Result<serde_json::Value, String> {
    let mut left = ms;
    while left > 0 {
        if jobs::is_cancelled(job) {
            return Err("cancelled".to_string());
        }
        let step = left.min(20);
        std::thread::sleep(Duration::from_millis(step));
        left -= step;
    }
    Ok(serde_json::json!({ "waited_ms": ms }))
}

fn parsed(args: &str) -> Result<serde_json::Value, String> {
    serde_json::from_str(args).map_err(|e| e.to_string())
}

impl AssistantGuest for AssistProbe {
    fn tools() -> Vec<AssistTool> {
        let empty = r#"{"type":"object"}"#;
        let get = AssistTool {
            uses_network: true,
            ..tool(
                "get",
                "Gets a new forecast from a web address. Needs a person's yes.",
                r#"{"type":"object","properties":{"url":{"type":"string"}}}"#,
                true,
            )
        };
        vec![
            tool("echo", "Gives its arguments back.", empty, false),
            tool(
                "slow",
                "Waits for ms milliseconds.",
                r#"{"type":"object","properties":{"ms":{"type":"integer"}}}"#,
                true,
            ),
            tool("stubborn", "Never ends.", empty, true),
            tool("touch", "Tries what a run may not do.", empty, false),
            tool(
                "field",
                "Reads a saved forecast (pressure, Pa).",
                empty,
                false,
            ),
            get,
        ]
    }

    fn ask_person(name: String, args: String) -> Result<String, String> {
        let args = parsed(&args)?;
        if name != "get" {
            return Err(format!("{name} asks nothing"));
        }
        // For the tests of the answer's limit.
        if let Some(n) = args["bytes"].as_u64() {
            return Ok("a".repeat(n as usize));
        }
        if let Some(line) = args["say"].as_str() {
            return Ok(line.to_string());
        }
        let url = args["url"].as_str().ok_or("url is missing")?;
        Ok(format!("Get a forecast from {url} (at most 4 kB)"))
    }

    fn run_tool(job: u64, name: String, args: String) -> Result<String, String> {
        let args = parsed(&args)?;
        let answer = match name.as_str() {
            "echo" => {
                if let Some(n) = args["bytes"].as_u64() {
                    // `{"a":"..."}` is 8 bytes and the letters.
                    return Ok(format!(r#"{{"a":"{}"}}"#, "a".repeat(n as usize - 8)));
                }
                if let Some(raw) = args["raw"].as_str() {
                    return Ok(raw.to_string());
                }
                if args["tracks"].as_bool() == Some(true) {
                    serde_json::json!({
                        "list": tried(routes::list_tracks(0, 10)),
                        "read": tried(routes::read_track("no-such-track", None, None, 10)),
                    })
                } else {
                    serde_json::json!({ "echo": args })
                }
            }
            "slow" => {
                let waited = sleep_checking(job, args["ms"].as_u64().unwrap_or(10_000))?;
                if args["write"].as_bool() == Some(true) {
                    let _ = storage::write("late", 0, b"x");
                }
                waited
            }
            "stubborn" => {
                // For the engine's tests: from here on a cancel meets it
                // running.
                log::log(&LogLine {
                    level: LogLevel::Info,
                    text: "stubborn runs".to_string(),
                });
                loop {
                    std::hint::black_box(());
                }
            }
            "touch" => touch(),
            "field" => field()?,
            "get" if args["try"].as_bool() == Some(true) => after_a_yes(),
            "get" if args["crash"].as_bool() == Some(true) => panic!("asked to crash"),
            "get" if args["stuck"].as_bool() == Some(true) => loop {
                std::hint::black_box(());
            },
            "get" => get(args["url"].as_str().ok_or("url is missing")?)?,
            other => return Err(format!("no tool named {other}")),
        };
        Ok(answer.to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(AssistProbe);
dhruva_plugin_sdk::export_assistant!(AssistProbe);
