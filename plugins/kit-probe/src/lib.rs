// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin for the test kit (`crates/dhruva-plugin-testkit`). Each
//! command does one thing with the host API and answers with a short text,
//! so a test can say exactly what it expects.

wit_bindgen::generate!({
    world: "kit-probe",
    path: "wit",
    generate_all,
});

use dhruva::plugin::chart_query::{
    CheckOptions, MaskArea, Segment, SegmentClass, check_segments, safety_depth_m, safety_mask,
};
use dhruva::plugin::fields::{Bbox, FieldLevel, FieldMeta, FieldQuantity, Grid};
use dhruva::plugin::types::*;
use dhruva::plugin::{drafts, fields, files, jobs, layers, log, net, notices, ui};
use exports::dhruva::plugin::guest::Guest;

struct KitProbe;

thread_local! {
    /// What `jobs.start` said in `init` (it cannot log there: some tests
    /// answer no request at load).
    static INIT_START: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

fn float(args: &[Arg], name: &str) -> Result<f64, String> {
    match args.iter().find(|(n, _)| n == name) {
        Some((_, Value::Float(f))) => Ok(*f),
        Some((_, Value::Int(i))) => Ok(*i as f64),
        _ => Err(format!("argument {name} (a number) is missing")),
    }
}

fn pos(args: &[Arg], name: &str) -> Result<LatLon, String> {
    match args.iter().find(|(n, _)| n == name) {
        Some((_, Value::Position(p))) => Ok(*p),
        _ => Err(format!("argument {name} (a position) is missing")),
    }
}

fn text(args: &[Arg], name: &str) -> Result<String, String> {
    match args.iter().find(|(n, _)| n == name) {
        Some((_, Value::Text(t))) => Ok(t.clone()),
        _ => Err(format!("argument {name} (a text) is missing")),
    }
}

fn class_name(c: SegmentClass) -> &'static str {
    match c {
        SegmentClass::Land => "land",
        SegmentClass::Shallow => "shallow",
        SegmentClass::Unknown => "unknown",
        SegmentClass::Clear => "clear",
    }
}

fn opts(args: &[Arg]) -> Result<CheckOptions, String> {
    Ok(CheckOptions {
        min_depth_m: float(args, "min_depth_m")?,
        clearance_m: float(args, "clearance_m")?,
    })
}

fn dot(at: LatLon, role: ColourRole) -> Feature {
    Feature {
        id: Some("dot".to_string()),
        details: None,
        role,
        geometry: Geometry::Point(PointGeometry {
            at,
            symbol: Symbol::Plugin(PluginSymbol::Dot),
            rotation_deg: 0.0,
            label: None,
        }),
    }
}

fn say(text: String) {
    log::log(&LogLine {
        level: LogLevel::Info,
        text,
    });
}

/// `jobs.start`, told in one line.
fn try_start(name: &str, args: &[Arg]) -> String {
    match jobs::start(name, args) {
        Ok(job) => format!("start {name}: job {job}"),
        Err(e) => format!("start {name}: {e:?}"),
    }
}

impl Guest for KitProbe {
    fn init(ctx: InitContext) -> Result<Offers, String> {
        let _ = ctx;
        // Not allowed from init: the engine says so.
        INIT_START.with(|c| *c.borrow_mut() = try_start("work", &[]));
        let cmd = |name: &str| CommandInfo {
            name: name.to_string(),
            title: name.to_string(),
            effect: EffectClass::Computes,
            is_job: false,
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
                menu: true,
            }],
            commands: [
                "check",
                "mask",
                "depth",
                "fields",
                "fetch",
                "download",
                "show",
                "messy",
                "start",
                "init-start",
            ]
            .into_iter()
            .map(cmd)
            .chain(["work", "work-at"].into_iter().map(|name| CommandInfo {
                is_job: true,
                takes_position: name == "work-at",
                ..cmd(name)
            }))
            .collect(),
            settings_schema: None,
            wants: vec![EventKind::Fix],
        })
    }

    fn on_event(e: Event) {
        // Not allowed from an event.
        if matches!(e, Event::Fix(_)) {
            say(format!("event {}", try_start("work", &[])));
        }
    }

    // What a press does, by the id of the node (a button the panel would
    // have). Each says what happened in the log.
    fn on_ui(_panel: String, node: String, _action: UiAction) {
        match node.as_str() {
            "start" => say(try_start("work", &[])),
            "start-with-args" => say(try_start(
                "work",
                &[
                    ("steps".to_string(), Value::Int(3)),
                    ("label".to_string(), Value::Text("x".to_string())),
                ],
            )),
            "start-at" => say(try_start(
                "work-at",
                &[(
                    "to".to_string(),
                    Value::Position(LatLon {
                        lat_deg: 60.0,
                        lon_deg: 5.0,
                    }),
                )],
            )),
            "start-twice" => {
                say(try_start("work", &[]));
                say(try_start("work", &[]));
            }
            "start-not-a-job" => say(try_start("check", &[])),
            "start-unknown" => say(try_start("nope", &[])),
            "start-bad-args" => say(try_start(
                "work",
                &[(
                    "to".to_string(),
                    Value::Position(LatLon {
                        lat_deg: 60.0,
                        lon_deg: 5.0,
                    }),
                )],
            )),
            // The person picks a file: the wait is theirs, not the call's.
            "pick" => say(match files::pick_file("Pick", &[]) {
                Ok(Some(f)) => format!("picked {} {}", f.name(), f.size_bytes()),
                Ok(None) => "pick cancelled".to_string(),
                Err(e) => format!("pick {e:?}"),
            }),
            _ => {}
        }
    }

    fn run_command(name: String, args: Vec<Arg>) -> Result<Value, String> {
        match name.as_str() {
            // check from, to, min_depth_m, clearance_m
            "check" => {
                let seg = Segment {
                    from: pos(&args, "from")?,
                    to: pos(&args, "to")?,
                };
                let r = check_segments(&[seg], opts(&args)?).map_err(|e| format!("{e:?}"))?;
                let r = r.first().ok_or("no result")?;
                Ok(Value::Text(match r.first_fail {
                    Some(p) => format!(
                        "{} {:.5} {:.5} base-map-only={}",
                        class_name(r.class),
                        p.lat_deg,
                        p.lon_deg,
                        r.base_map_only
                    ),
                    None => class_name(r.class).to_string(),
                }))
            }
            // mask south, west, north, east, cell_deg, min_depth_m, clearance_m
            "mask" => {
                let area = MaskArea {
                    south_deg: float(&args, "south")?,
                    west_deg: float(&args, "west")?,
                    north_deg: float(&args, "north")?,
                    east_deg: float(&args, "east")?,
                };
                let g = safety_mask(area, float(&args, "cell_deg")?, opts(&args)?)
                    .map_err(|e| format!("{e:?}"))?;
                let mut rows = Vec::new();
                for r in 0..g.rows as usize {
                    let mut line = String::new();
                    for c in 0..g.columns as usize {
                        let i = r * g.columns as usize + c;
                        let v = (g.cells[i / 4] >> ((i % 4) * 2)) & 3;
                        line.push(char::from(b'0' + v));
                    }
                    rows.push(line);
                }
                Ok(Value::Text(format!(
                    "{}x{} {}",
                    g.columns,
                    g.rows,
                    rows.join("/")
                )))
            }
            "depth" => safety_depth_m()
                .map(Value::Float)
                .map_err(|e| format!("{e:?}")),
            // Publishes a 2 by 2 field (u = 1 to 4 over the corners, v = 0),
            // samples it in the middle and returns u.
            "fields" => {
                let area = Bbox {
                    south_deg: 0.0,
                    west_deg: 0.0,
                    north_deg: 1.0,
                    east_deg: 1.0,
                };
                let meta = FieldMeta {
                    dataset: "probe.run1".to_string(),
                    quantity: FieldQuantity::WindMps,
                    level: FieldLevel::HeightM(10.0),
                    part: 0,
                    run_time_ms: 0,
                    valid_times_ms: vec![0],
                    source: "probe".to_string(),
                };
                let grid = Grid {
                    area,
                    columns: 2,
                    rows: 2,
                    values: vec![1.0, 2.0, 3.0, 4.0, 0.0, 0.0, 0.0, 0.0],
                };
                let id = fields::publish(&meta, &[grid]).map_err(|e| format!("{e:?}"))?;
                let at = LatLon {
                    lat_deg: 0.5,
                    lon_deg: 0.5,
                };
                let s = fields::sample(&[id], &[at], 0).map_err(|e| format!("{e:?}"))?;
                Ok(Value::Float(f64::from(s[0][0])))
            }
            // fetch url: GET it, answer "status body"
            "fetch" => {
                let req = FetchRequest {
                    method: HttpMethod::Get,
                    url: text(&args, "url")?,
                    headers: Vec::new(),
                    body: Vec::new(),
                    to_file: None,
                };
                let r = net::fetch(&req).map_err(|e| format!("{e:?}"))?;
                Ok(Value::Text(format!(
                    "{} {}",
                    r.status,
                    String::from_utf8_lossy(&r.body)
                )))
            }
            // download url name: GET it into the data folder, answer
            // "status file-bytes body-length"
            "download" => {
                let req = FetchRequest {
                    method: HttpMethod::Get,
                    url: text(&args, "url")?,
                    headers: Vec::new(),
                    body: Vec::new(),
                    to_file: Some(text(&args, "name")?),
                };
                let r = net::fetch(&req).map_err(|e| format!("{e:?}"))?;
                Ok(Value::Text(format!(
                    "{} {:?} {}",
                    r.status,
                    r.file_bytes,
                    r.body.len()
                )))
            }
            // A layer, a panel, a notice and a draft.
            "show" => {
                let at = LatLon {
                    lat_deg: 60.0,
                    lon_deg: 5.0,
                };
                layers::set_layer(&LayerData {
                    layer: "probe".to_string(),
                    features: vec![dot(at, ColourRole::Primary)],
                })
                .map_err(|e| format!("{e:?}"))?;
                // API 1.0 defines no hint: the kit warns, the app ignores it.
                ui::set_panel(
                    "main",
                    &[UiFlatNode {
                        id: "t".to_string(),
                        kind: UiKind::Text(UiText {
                            text: "hello".to_string(),
                            style: TextStyle::Body,
                        }),
                        child_count: 0,
                        off: None,
                        hints: vec![("sparkle".to_string(), "yes".to_string())],
                    }],
                )
                .map_err(|e| format!("{e:?}"))?;
                notices::raise(&Notice {
                    title: "Probe".to_string(),
                    text: "A notice".to_string(),
                    level: Level::Info,
                    sound: false,
                })
                .map_err(|e| format!("{e:?}"))?;
                let id = drafts::propose(&DraftProposal {
                    data: ProposedData::NewMarks(vec![MarkData {
                        id: String::new(),
                        name: "Probe mark".to_string(),
                        at,
                    }]),
                    note: Some("from the probe".to_string()),
                })
                .map_err(|e| format!("{e:?}"))?;
                Ok(Value::Text(id))
            }
            // A layer and a panel that break the author rules the kit checks
            // (the host lets them through): two features with one id, a
            // polygon of two points, two panel nodes with one id.
            "messy" => {
                let at = LatLon {
                    lat_deg: 60.0,
                    lon_deg: 5.0,
                };
                let poly = Feature {
                    id: Some("same".to_string()),
                    details: None,
                    role: ColourRole::Caution,
                    geometry: Geometry::Polygon(PolygonGeometry {
                        points: vec![at, at],
                        width_mm: 0.3,
                        style: LineStyle::Solid,
                        fill_alpha: 0,
                    }),
                };
                let mut d = dot(at, ColourRole::Primary);
                d.id = Some("same".to_string());
                layers::set_layer(&LayerData {
                    layer: "probe".to_string(),
                    features: vec![d, poly],
                })
                .map_err(|e| format!("{e:?}"))?;
                let node = |id: &str, kids: u32, kind: UiKind| UiFlatNode {
                    id: id.to_string(),
                    kind,
                    child_count: kids,
                    off: None,
                    hints: Vec::new(),
                };
                let t = |s: &str| {
                    UiKind::Text(UiText {
                        text: s.to_string(),
                        style: TextStyle::Body,
                    })
                };
                ui::set_panel(
                    "main",
                    &[
                        node("root", 2, UiKind::Column),
                        node("a", 0, t("one")),
                        node("a", 0, t("two")),
                    ],
                )
                .map_err(|e| format!("{e:?}"))?;
                Ok(Value::Bool(true))
            }
            // Not allowed from a command.
            "start" => Ok(Value::Text(try_start("work", &[]))),
            "init-start" => Ok(Value::Text(INIT_START.with(|c| c.borrow().clone()))),
            other => Err(format!("no command {other}")),
        }
    }

    fn run_job(job: u64, name: String, args: Vec<Arg>) -> Result<Value, String> {
        match name.as_str() {
            "work" | "work-at" => {
                jobs::progress(job, Some(0.5), "half").map_err(|e| format!("{e:?}"))?;
                // Not allowed from a job, and not `busy` either.
                say(format!("job {}", try_start("work", &[])));
                Ok(Value::Text(format!("{name} {job} args={}", args.len())))
            }
            _ => Err("no jobs".to_string()),
        }
    }
}

export!(KitProbe);
