// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Decoded memory is bounded: hostile frames near 16 MiB, built from the
//! smallest elements of every collection in the protocol, are refused or stay
//! under a stated memory bound. A counting global allocator measures the peak.
//!
//! One test function runs all cases one after the other, so the counter
//! sees one decode at a time. Set `BOUNDS_CASE=<name>` to run a single case.

use dhruva_plugin_protocol::*;
use serde::{Serialize, de::DeserializeOwned};
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The counters and `ELEMS` are global: the tests here run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
/// 0: crafted frames are ~16 MiB; n: they hold n elements (sanity check).
static ELEMS: AtomicUsize = AtomicUsize::new(0);
/// Safety net so a missing bound fails the test instead of eating the machine.
const HARD_CAP: usize = 768 << 20;

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let now = LIVE.fetch_add(l.size(), Relaxed) + l.size();
        if now > HARD_CAP {
            LIVE.fetch_sub(l.size(), Relaxed);
            return std::ptr::null_mut();
        }
        PEAK.fetch_max(now, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

/// The stated bound: the 16 MiB body copy, plus the 64 MiB decode budget with
/// room for one `Vec` growth step, plus slack. The allocator here counts the
/// bytes *requested* (`Layout::size`), not allocator overhead or slack.
const MEM_BOUND: usize = 128 << 20;
const TARGET_BODY: usize = MAX_FRAME_BYTES as usize - 1024;

fn varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// A body of about 16 MiB: `template` is a message whose collection is empty
/// and is followed by `suffix` bytes of other fields; the empty collection is
/// replaced by as many copies of `elem` as fit.
fn craft(template: &impl Serialize, suffix: usize, elem: &impl Serialize) -> Vec<u8> {
    let t = postcard::to_allocvec(template).unwrap();
    let cut = t.len() - suffix - 1;
    assert_eq!(t[cut], 0, "template: empty collection not where expected");
    let e = postcard::to_allocvec(elem).unwrap();
    let count = match ELEMS.load(Relaxed) {
        0 => (TARGET_BODY - cut - suffix - 5) / e.len(),
        n => n,
    };
    let mut body = t[..cut].to_vec();
    varint(count as u64, &mut body);
    for _ in 0..count {
        body.extend_from_slice(&e);
    }
    body.extend_from_slice(&t[cut + 1..]);
    assert!(body.len() <= MAX_FRAME_BYTES as usize);
    body
}

fn peak_of<M: DeserializeOwned>(body: &[u8]) -> (bool, usize, String) {
    let mut frame = (body.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(body);
    let base = LIVE.load(Relaxed);
    PEAK.store(base, Relaxed);
    let r = read_frame::<_, M>(&mut Cursor::new(&frame[..]));
    let peak = PEAK.load(Relaxed) - base;
    let is_decode_err = matches!(r, Err(FrameError::Decode(_)));
    let what = match &r {
        Ok(_) => "decoded Ok".to_string(),
        Err(e) => e.to_string(),
    };
    drop(r);
    (is_decode_err, peak, what)
}

fn pt() -> LatLon {
    LatLon {
        lat_deg: 0.0,
        lon_deg: 0.0,
    }
}
fn s() -> String {
    String::new()
}
fn reply(r: Reply) -> ToHost {
    ToHost::Reply {
        req: ReqId(1),
        result: Ok(r),
    }
}
fn call(c: Call) -> ToHost {
    ToHost::Call {
        id: CallId(1),
        plugin: PluginId(s()),
        call: c,
    }
}
fn load(permissions: Vec<Permission>) -> ToHost {
    ToHost::Load {
        plugin: PluginId(s()),
        wasm: vec![],
        compiled: None,
        limits: Limits {
            memory_bytes: 0,
            init_ms: 0,
            quick_ms: 0,
            storage_bytes: 0,
        },
        first_run: false,
        settings_json: s(),
        permissions,
    }
}
fn offers(o: Offers) -> FromHost {
    FromHost::Loaded {
        plugin: PluginId(s()),
        offers: o,
        compiled: None,
        tools: Vec::new(),
    }
}
fn no_offers() -> Offers {
    Offers {
        layers: vec![],
        panels: vec![],
        commands: vec![],
        settings_schema: None,
        wants: vec![],
    }
}
fn request(r: Request) -> FromHost {
    FromHost::Request {
        plugin: PluginId(s()),
        req: ReqId(1),
        request: r,
    }
}
fn layer(features: Vec<Feature>) -> Request {
    Request::SetLayer(LayerData {
        times: Vec::new(),
        layer: s(),
        features,
    })
}
fn text_feature() -> Feature {
    Feature {
        id: None,
        details: None,
        role: ColourRole::Primary,
        geometry: Geometry::Text {
            at: pt(),
            text: s(),
        },
    }
}
fn panel(kind: UiKind) -> FromHost {
    request(Request::SetPanel {
        panel: s(),
        tree: UiNode::new("a", kind, vec![]),
    })
}
fn draft(d: ProposedData) -> FromHost {
    request(Request::Propose(DraftProposal {
        data: d,
        note: None,
    }))
}
fn route(points: Vec<LatLon>) -> RouteData {
    RouteData { name: s(), points }
}

enum K {
    To,
    From,
}

fn run_cases(only: Option<String>) -> Vec<String> {
    let mut bad = Vec::new();
    let hdr = (s(), s());
    let series = || Series {
        name: s(),
        points: vec![],
    };
    macro_rules! case {
        ($name:expr, $kind:expr, $body:expr $(,)?) => {
            if only.as_deref().is_none_or(|o| o == $name) {
                let body = $body;
                let (decode_err, peak, what) = match $kind {
                    K::To => peak_of::<ToHost>(&body),
                    K::From => peak_of::<FromHost>(&body),
                };
                println!(
                    "{}: body {} B, peak {} MiB, {what}",
                    $name,
                    body.len(),
                    peak >> 20
                );
                if ELEMS.load(Relaxed) != 0 {
                    if what != "decoded Ok" {
                        bad.push(format!("{}: small frame refused: {what}", $name));
                    }
                } else if !decode_err || peak > MEM_BOUND {
                    bad.push(format!("{}: {what}, peak {} MiB", $name, peak >> 20));
                }
            }
        };
    }
    case!(
        "routes",
        K::To,
        craft(
            &reply(Reply::Routes(vec![])),
            0,
            &RouteSummary {
                id: s(),
                name: s(),
                length_nm: 0.0
            }
        )
    );
    case!(
        "marks",
        K::To,
        craft(
            &reply(Reply::Marks(vec![])),
            0,
            &MarkData {
                id: s(),
                name: s(),
                at: pt()
            }
        )
    );
    case!(
        "tracks_page",
        K::To,
        craft(
            &reply(Reply::Tracks {
                items: vec![],
                total: 0
            }),
            1,
            &TrackInfo {
                id: s(),
                name: s(),
                points: 0,
                length_nm: 0.0
            }
        )
    );
    case!(
        "track_points",
        K::To,
        craft(
            &reply(Reply::Track(TrackData {
                name: s(),
                points: vec![]
            })),
            0,
            &(0i64, pt())
        )
    );
    case!(
        "active_points",
        K::To,
        craft(
            &reply(Reply::Active {
                route: None,
                points: vec![],
                follow: None
            }),
            1,
            &pt()
        )
    );
    case!(
        "route_points",
        K::To,
        craft(&reply(Reply::Route(Some(route(vec![])))), 0, &pt())
    );
    case!(
        "fetched_headers",
        K::To,
        craft(
            &reply(Reply::Fetched {
                status: 200,
                headers: vec![],
                body: vec![],
                file_bytes: None,
            }),
            2,
            &hdr,
        ),
    );
    case!(
        "command_args",
        K::To,
        craft(
            &call(Call::Command {
                name: s(),
                args: vec![]
            }),
            0,
            &(s(), Value::Bool(false))
        )
    );
    case!(
        "job_args",
        K::To,
        craft(
            &call(Call::Job {
                job: 1,
                name: s(),
                args: vec![]
            }),
            0,
            &(s(), Value::Bool(false))
        )
    );
    case!(
        "load_permissions",
        K::To,
        craft(&load(vec![]), 1, &Permission::Position)
    );
    case!(
        "offers_layers",
        K::From,
        craft(&offers(no_offers()), 6, &LayerInfo { id: s(), name: s() })
    );
    case!(
        "offers_panels",
        K::From,
        craft(
            &offers(no_offers()),
            5,
            &PanelInfo {
                id: s(),
                title: s()
            }
        )
    );
    case!(
        "offers_commands",
        K::From,
        craft(
            &offers(no_offers()),
            4,
            &CommandInfo {
                name: s(),
                title: s(),
                effect: EffectClass::Reads,
                is_job: false,
                takes_position: false,
            },
        ),
    );
    case!(
        "offers_wants",
        K::From,
        craft(&offers(no_offers()), 2, &EventKind::Fix)
    );
    case!(
        "loaded_tools",
        K::From,
        craft(
            &offers(no_offers()),
            0,
            &AssistTool {
                name: s(),
                description: s(),
                input_schema: s(),
                is_job: false,
                uses_network: false,
            }
        )
    );
    case!(
        "layer_features",
        K::From,
        craft(&request(layer(vec![])), 1, &text_feature())
    );
    case!(
        "layer_times",
        K::From,
        craft(
            &request(layer(vec![])),
            0,
            &TimeRange {
                from_ms: 0,
                to_ms: 1
            }
        )
    );
    case!(
        "feature_points",
        K::From,
        craft(
            &request(layer(vec![Feature {
                id: None,
                details: None,
                role: ColourRole::Primary,
                geometry: Geometry::Polyline {
                    points: vec![],
                    width_mm: 1.0,
                    style: LineStyle::Solid,
                    label: None,
                },
            }])),
            7,
            &pt(),
        ),
    );
    case!(
        "draft_route_points",
        K::From,
        craft(&draft(ProposedData::NewRoute(route(vec![]))), 1, &pt())
    );
    case!(
        "draft_named_route_points",
        K::From,
        craft(
            &draft(ProposedData::NewNamedRoute(NamedRouteData {
                name: s(),
                points: vec![],
            })),
            1,
            &RoutePoint {
                at: pt(),
                name: None,
                note: None,
                eta_ms: None,
            },
        )
    );
    case!(
        "draft_marks",
        K::From,
        craft(
            &draft(ProposedData::NewMarks(vec![])),
            1,
            &MarkData {
                id: s(),
                name: s(),
                at: pt()
            }
        )
    );
    case!(
        "draft_track_points",
        K::From,
        craft(
            &draft(ProposedData::NewTrack(TrackData {
                name: s(),
                points: vec![],
            })),
            1,
            &(0i64, pt()),
        ),
    );
    case!(
        "fetch_headers",
        K::From,
        craft(
            &request(Request::Fetch(FetchRequest {
                method: HttpMethod::Get,
                url: s(),
                headers: vec![],
                body: vec![],
                to_file: None,
            })),
            2,
            &hdr,
        ),
    );
    case!(
        "pick_extensions",
        K::From,
        craft(
            &request(Request::PickFile {
                title: s(),
                extensions: vec![]
            }),
            0,
            &s()
        )
    );
    case!(
        "ui_facts",
        K::From,
        craft(&panel(UiKind::Facts { rows: vec![] }), 3, &hdr)
    );
    case!(
        "ui_table_columns",
        K::From,
        craft(
            &panel(UiKind::Table {
                columns: vec![],
                rows: vec![]
            }),
            4,
            &s()
        )
    );
    case!(
        "ui_table_rows",
        K::From,
        craft(
            &panel(UiKind::Table {
                columns: vec![],
                rows: vec![],
            }),
            3,
            &Vec::<String>::new(),
        ),
    );
    case!(
        "ui_table_cells",
        K::From,
        craft(
            &panel(UiKind::Table {
                columns: vec![],
                rows: vec![vec![]],
            }),
            3,
            &s(),
        ),
    );
    case!(
        "ui_chart_series",
        K::From,
        craft(
            &panel(UiKind::Chart {
                kind: ChartKind::Line,
                x: Axis::Time,
                series: vec![],
            }),
            3,
            &series(),
        ),
    );
    case!(
        "ui_chart_points",
        K::From,
        craft(
            &panel(UiKind::Chart {
                kind: ChartKind::Line,
                x: Axis::Time,
                series: vec![series()],
            }),
            3,
            &(0f64, 0f64),
        ),
    );
    case!(
        "ui_choice_options",
        K::From,
        craft(
            &panel(UiKind::Choice {
                label: s(),
                options: vec![],
                selected: 0,
            }),
            4,
            &s(),
        ),
    );
    case!("ui_hints", K::From, craft(&panel(UiKind::Column), 0, &hdr));

    bad
}

#[test]
fn worst_case_frames_stay_bounded() {
    let _one_at_a_time = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let bad = run_cases(std::env::var("BOUNDS_CASE").ok());
    assert!(bad.is_empty(), "unbounded decode:\n{}", bad.join("\n"));
}

// ---- the stated limits: at the limit passes, one over is refused

fn wire<M: Serialize>(m: &M) -> Vec<u8> {
    let mut buf = Vec::new();
    write_frame(&mut buf, m).unwrap();
    buf
}

fn back<M: DeserializeOwned>(m: &impl Serialize) -> Result<M, FrameError> {
    read_frame(&mut Cursor::new(wire(m)))
}

fn limit_pair<M: Serialize + DeserializeOwned>(at: impl Fn(usize) -> M, limit: usize, what: &str) {
    assert!(back::<M>(&at(limit)).is_ok(), "{what}: {limit} should pass");
    let err = back::<M>(&at(limit + 1)).map(|_| ()).unwrap_err();
    assert!(
        matches!(err, FrameError::Decode(_)),
        "{what}: {limit}+1 gave {err:?}"
    );
}

#[test]
fn stated_limits_hold() {
    let _one_at_a_time = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let hdr = |n: usize| vec![(s(), s()); n];
    limit_pair(
        |n| FetchRequest {
            method: HttpMethod::Get,
            url: s(),
            headers: hdr(n),
            body: vec![],
            to_file: None,
        },
        MAX_REQUEST_HEADERS,
        "request headers",
    );
    limit_pair(
        |n| FetchRequest {
            method: HttpMethod::Post,
            url: s(),
            headers: vec![],
            body: vec![0; n],
            to_file: None,
        },
        MAX_FETCH_BODY,
        "fetch body",
    );
    limit_pair(
        |n| Reply::Fetched {
            status: 200,
            headers: vec![],
            body: vec![0; n],
            file_bytes: None,
        },
        MAX_FETCHED_BODY,
        "fetched body",
    );
    let mark = || MarkData {
        id: s(),
        name: s(),
        at: pt(),
    };
    limit_pair(
        |n| reply(Reply::Marks(vec![mark(); n])),
        MAX_MARKS_IN_BOX,
        "marks in a box",
    );
    limit_pair(
        |n| {
            reply(Reply::Tracks {
                items: vec![
                    TrackInfo {
                        id: s(),
                        name: s(),
                        points: 0,
                        length_nm: 0.0
                    };
                    n
                ],
                total: 0,
            })
        },
        MAX_TRACKS_PAGE,
        "tracks per page",
    );
    limit_pair(
        |n| {
            reply(Reply::Track(TrackData {
                name: s(),
                points: vec![(0, pt()); n],
            }))
        },
        MAX_READ_POINTS,
        "track points read",
    );
    limit_pair(
        |n| {
            reply(Reply::Active {
                route: None,
                points: vec![pt(); n],
                follow: None,
            })
        },
        MAX_READ_POINTS,
        "active route points",
    );
    limit_pair(
        |n| {
            request(Request::ReadTracks {
                page: 0,
                page_size: n as u16,
            })
        },
        MAX_TRACKS_PAGE,
        "tracks page size",
    );
    limit_pair(
        |n| LayerData {
            times: Vec::new(),
            layer: s(),
            features: vec![text_feature(); n],
        },
        MAX_FEATURES,
        "features",
    );
    // The ranges of a time-based layer are capped like its features.
    limit_pair(
        |n| LayerData {
            times: vec![
                TimeRange {
                    from_ms: 0,
                    to_ms: 1
                };
                n
            ],
            layer: s(),
            features: Vec::new(),
        },
        MAX_FEATURES,
        "layer time ranges",
    );
    limit_pair(
        |n| LayerPart {
            times: vec![
                TimeRange {
                    from_ms: 0,
                    to_ms: 1
                };
                n
            ],
            layer: s(),
            seq: 0,
            features: Vec::new(),
        },
        MAX_FEATURES,
        "layer part time ranges",
    );
    limit_pair(
        |n| Geometry::Polyline {
            points: vec![pt(); n],
            width_mm: 1.0,
            style: LineStyle::Solid,
            label: None,
        },
        MAX_FEATURE_POINTS,
        "feature points",
    );
    limit_pair(
        |n| UiKind::Table {
            columns: vec![],
            rows: vec![vec![]; n],
        },
        MAX_TABLE_ROWS,
        "table rows",
    );
    limit_pair(
        |n| UiKind::Table {
            columns: vec![],
            rows: vec![vec![s(); n]],
        },
        MAX_TABLE_COLUMNS,
        "table cells",
    );
    limit_pair(
        |n| UiKind::DataTable {
            columns: vec![],
            rows: vec![vec![]; n],
        },
        MAX_TABLE_ROWS,
        "data table rows",
    );
    limit_pair(
        |n| UiKind::DataTable {
            columns: vec![],
            rows: vec![vec![Cell::Text(s()); n]],
        },
        MAX_TABLE_COLUMNS,
        "data table cells",
    );
    limit_pair(
        |n| UiKind::DataChart {
            kind: ChartKind::Line,
            x: Axis::Time,
            y: Quantity::HeightM,
            series: vec![
                Series {
                    name: s(),
                    points: vec![]
                };
                n
            ],
        },
        MAX_SERIES,
        "data chart series",
    );
    limit_pair(
        |n| UiKind::Chart {
            kind: ChartKind::Bar,
            x: Axis::Time,
            series: vec![
                Series {
                    name: s(),
                    points: vec![]
                };
                n
            ],
        },
        MAX_SERIES,
        "series",
    );
    limit_pair(
        |n| Series {
            name: s(),
            points: vec![(0.0, 0.0); n],
        },
        MAX_SERIES_POINTS,
        "series points",
    );
    limit_pair(
        |n| Offers {
            settings_schema: Some("x".repeat(n)),
            ..no_offers()
        },
        MAX_SETTINGS_BYTES,
        "schema",
    );
    limit_pair(
        |n| PluginId("a".repeat(n)),
        MAX_PLUGIN_ID_BYTES,
        "plugin id",
    );
    limit_pair(
        |n| Notice {
            title: "é".repeat(n),
            text: s(),
            level: Level::Info,
            sound: false,
        },
        MAX_NOTICE_TITLE_CHARS,
        "notice title (chars)",
    );
    limit_pair(
        |n| Notice {
            title: s(),
            text: "é".repeat(n),
            level: Level::Info,
            sound: false,
        },
        MAX_NOTICE_TEXT_CHARS,
        "notice text (chars)",
    );
    limit_pair(
        |n| UiAction::SetText("é".repeat(n)),
        MAX_TEXT_FIELD_CHARS,
        "text field (chars)",
    );
}

#[test]
fn legit_messages_at_the_limits_are_not_refused() {
    let _one_at_a_time = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // The decode budget must not refuse honest data: the most features and
    // route points, each as small as it can be on the wire.
    let m = FromHost::Request {
        plugin: PluginId(s()),
        req: ReqId(1),
        request: layer(vec![text_feature(); MAX_FEATURES]),
    };
    assert!(back::<FromHost>(&m).is_ok(), "200,000 minimal features");
    let m = reply(Reply::Route(Some(route(vec![pt(); MAX_ROUTE_POINTS]))));
    assert!(back::<ToHost>(&m).is_ok(), "100,000 route points");
    let m = reply(Reply::Marks(vec![
        MarkData {
            id: s(),
            name: s(),
            at: pt()
        };
        MAX_MARKS_IN_BOX
    ]));
    assert!(back::<ToHost>(&m).is_ok(), "300 marks");
    // A table at its limits: a cell is 1-2 wire bytes but 24 bytes in memory
    // (the worst ratio of any valid message).
    for cell in ["", "x"] {
        let rows = vec![vec![cell.to_string(); MAX_TABLE_COLUMNS]; MAX_TABLE_ROWS];
        let kind = UiKind::Table {
            columns: vec![],
            rows,
        };
        let m = request(Request::SetPanel {
            panel: s(),
            tree: UiNode::new("t", kind, vec![]),
        });
        assert!(
            back::<FromHost>(&m).is_ok(),
            "500 x 64 table of {cell:?} cells"
        );
    }
}

#[test]
fn crafted_frames_are_well_formed() {
    let _one_at_a_time = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // The worst-case frames above are refused for their size, not because
    // they are malformed: the same frames with 2 elements decode fine.
    // (Runs in the same binary as the allocator test: keep them in order.)
    ELEMS.store(2, Relaxed);
    let bad = run_cases(None);
    ELEMS.store(0, Relaxed);
    assert!(
        bad.is_empty(),
        "malformed crafted frames:\n{}",
        bad.join("\n")
    );
}

fn no_off() -> Option<String> {
    None
}
fn no_hints() -> Vec<(String, String)> {
    vec![]
}

fn tables_body(leaves: usize) -> Vec<u8> {
    let leaf = postcard::to_allocvec(&(
        "a".to_string(),
        UiKind::Table {
            columns: vec![],
            rows: vec![vec![s(); MAX_TABLE_COLUMNS]; MAX_TABLE_ROWS],
        },
        0u32,
        no_off(),
        no_hints(),
    ))
    .unwrap();
    let root_of = |kids: u32| {
        let r = ("r".to_string(), UiKind::Column, kids, no_off(), no_hints());
        postcard::to_allocvec(&r).unwrap()
    };
    let (root, root0) = (root_of(leaves as u32), root_of(0));
    let t = postcard::to_allocvec(&request(Request::SetPanel {
        panel: s(),
        tree: UiNode::new("r", UiKind::Column, vec![]),
    }))
    .unwrap();
    // The template ends with: node count (1 byte), then the root element.
    let mut body = t[..t.len() - (1 + root0.len())].to_vec();
    varint(leaves as u64 + 1, &mut body);
    body.extend_from_slice(&root);
    for _ in 0..leaves {
        body.extend_from_slice(&leaf);
    }
    body
}

#[test]
fn many_small_collections_spend_the_budget_and_stop() {
    let _one_at_a_time = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // A panel of 500 tables, each 500 rows x 64 empty cells: every table is
    // legal and small on the wire (32 KB), but together they would decode to
    // ~380 MB. The budget refuses the frame part-way.
    let (ok, _, what) = peak_of::<FromHost>(&tables_body(1));
    assert!(
        what == "decoded Ok",
        "well-formed with 1 table: {ok} {what}"
    );
    let body = tables_body(500);
    assert!(body.len() <= MAX_FRAME_BYTES as usize, "{}", body.len());
    let (decode_err, peak, what) = peak_of::<FromHost>(&body);
    println!(
        "tables: body {} B, peak {} MiB, {what}",
        body.len(),
        peak >> 20
    );
    assert!(decode_err, "{what}");
    assert!(peak <= MEM_BOUND, "peak {} MiB", peak >> 20);
}

#[test]
fn large_honest_frames_are_accepted() {
    let _one_at_a_time = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let big = TARGET_BODY - 64;
    let text = FromHost::LoadFailed {
        plugin: PluginId(s()),
        text: "x".repeat(big),
    };
    let compiled = FromHost::Loaded {
        plugin: PluginId(s()),
        offers: no_offers(),
        compiled: Some(vec![7; big]),
        tools: Vec::new(),
    };
    for (name, m) in [("LoadFailed.text", text), ("Loaded.compiled", compiled)] {
        let body = postcard::to_allocvec(&m).unwrap();
        drop(m);
        let (decode_err, peak, what) = peak_of::<FromHost>(&body);
        println!(
            "{name}: body {} B, peak {} MiB, {what}",
            body.len(),
            peak >> 20
        );
        assert!(!decode_err && what == "decoded Ok", "{name}: {what}");
        assert!(peak <= MEM_BOUND, "{name}: peak {} MiB", peak >> 20);
    }
}
