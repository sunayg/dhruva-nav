// SPDX-License-Identifier: Apache-2.0 OR MIT
use dhruva_plugin_protocol::*;
use std::fmt::Debug;
use std::io::{Cursor, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;

fn id(s: &str) -> PluginId {
    PluginId(s.to_string())
}

fn pt(lat_deg: f64, lon_deg: f64) -> LatLon {
    LatLon { lat_deg, lon_deg }
}

fn round_trip<M: serde::Serialize + serde::de::DeserializeOwned + PartialEq + Debug>(m: M) {
    let mut buf = Vec::new();
    write_frame(&mut buf, &m).expect("write");
    let back: M = read_frame(&mut Cursor::new(buf)).expect("read");
    assert_eq!(back, m);
}

fn small_tree() -> UiNode {
    UiNode::new(
        "root",
        UiKind::Column,
        vec![
            UiNode::new(
                "sec",
                UiKind::Section {
                    title: "Rings".into(),
                },
                vec![
                    UiNode::new(
                        "t",
                        UiKind::Text {
                            text: "hi".into(),
                            style: TextStyle::Body,
                        },
                        vec![],
                    ),
                    UiNode::new("d", UiKind::Divider, vec![]),
                ],
            ),
            UiNode::new(
                "go",
                UiKind::Button {
                    label: "Refresh".into(),
                    style: ButtonStyle::Primary,
                },
                vec![],
            ),
        ],
    )
}

fn offers() -> Offers {
    Offers {
        layers: vec![LayerInfo {
            id: "rings".into(),
            name: "Rings".into(),
        }],
        panels: vec![PanelInfo {
            id: "main".into(),
            title: "Range rings".into(),
        }],
        commands: vec![CommandInfo {
            name: "go".into(),
            title: "Go".into(),
            effect: EffectClass::Computes,
            is_job: true,
            takes_position: true,
        }],
        settings_schema: Some("{}".into()),
        wants: vec![EventKind::Fix, EventKind::Paused],
    }
}

fn fix() -> FixData {
    FixData {
        at: pt(50.1, -1.2),
        cog_deg: Some(90.0),
        sog_kn: Some(5.5),
        accuracy_m: None,
        utc_ms: 1_700_000_000_000,
        simulated: true,
    }
}

fn load_msg() -> ToHost {
    ToHost::Load {
        plugin: id("org.example.rings"),
        wasm: vec![0, 97, 115, 109],
        compiled: None,
        limits: Limits {
            memory_bytes: 128 << 20,
            init_ms: 5000,
            quick_ms: 2000,
            storage_bytes: 8 << 20,
        },
        first_run: true,
        settings_json: "{\"rings\":3}".into(),
        permissions: vec![Permission::Position, Permission::Network],
    }
}

#[test]
fn round_trips_every_message_kind() {
    let p = id("org.example.rings");
    let to_host = vec![
        ToHost::Hello {
            version: PROTOCOL_VERSION,
        },
        load_msg(),
        ToHost::Unload { plugin: p.clone() },
        ToHost::Call {
            id: CallId(1),
            plugin: p.clone(),
            call: Call::Init,
        },
        ToHost::Call {
            id: CallId(2),
            plugin: p.clone(),
            call: Call::Event(Event::Fix(fix())),
        },
        ToHost::Call {
            id: CallId(3),
            plugin: p.clone(),
            call: Call::Ui {
                panel: "main".into(),
                node: "go".into(),
                action: UiAction::Press,
            },
        },
        ToHost::Call {
            id: CallId(4),
            plugin: p.clone(),
            call: Call::Command {
                name: "go".into(),
                args: vec![("at".into(), Value::Position(pt(1.0, 2.0)))],
            },
        },
        ToHost::Call {
            id: CallId(5),
            plugin: p.clone(),
            call: Call::Job {
                job: 9,
                name: "route".into(),
                args: vec![("n".into(), Value::Int(3))],
            },
        },
        ToHost::Call {
            id: CallId(6),
            plugin: p.clone(),
            call: Call::AssistAsk {
                name: "get".into(),
                args: "{}".into(),
            },
        },
        ToHost::Call {
            id: CallId(7),
            plugin: p.clone(),
            call: Call::Assist {
                job: 10,
                name: "get".into(),
                args: "{}".into(),
                is_job: true,
            },
        },
        ToHost::Reply {
            req: ReqId(7),
            result: Ok(Reply::Fix(Some(fix()))),
        },
        ToHost::Reply {
            req: ReqId(8),
            result: Ok(Reply::Cancelled),
        },
        ToHost::Reply {
            req: ReqId(9),
            result: Ok(Reply::Picked {
                pick: 3,
                name: "grib.grb2".into(),
                size_bytes: 12_345,
            }),
        },
        ToHost::Reply {
            req: ReqId(10),
            result: Ok(Reply::Fetched {
                status: 200,
                headers: vec![("a".into(), "b".into())],
                body: vec![1, 2, 3],
                file_bytes: Some(3),
            }),
        },
        ToHost::Reply {
            req: ReqId(11),
            result: Err(HostError::NotAllowed),
        },
        ToHost::Reply {
            req: ReqId(12),
            result: Ok(Reply::Marks(vec![MarkData {
                id: "m1".into(),
                name: "Home".into(),
                at: pt(50.0, -4.0),
            }])),
        },
        ToHost::Reply {
            req: ReqId(13),
            result: Ok(Reply::Mark(None)),
        },
        ToHost::Reply {
            req: ReqId(14),
            result: Ok(Reply::Tracks {
                items: vec![TrackInfo {
                    id: "t1".into(),
                    name: "Sunday".into(),
                    points: 120,
                    length_nm: 12.5,
                }],
                total: 41,
            }),
        },
        ToHost::Reply {
            req: ReqId(15),
            result: Ok(Reply::Track(TrackData {
                name: "Sunday".into(),
                points: vec![(1, pt(1.0, 1.0)), (2, pt(1.1, 1.1))],
            })),
        },
        ToHost::Reply {
            req: ReqId(16),
            result: Ok(Reply::Active {
                route: Some(ActiveRoute {
                    id: "r1".into(),
                    name: "Passage".into(),
                    legs: 2,
                    length_nm: 20.5,
                }),
                points: vec![pt(1.0, 1.0), pt(2.0, 2.0), pt(3.0, 3.0)],
                follow: Some(FollowStatus {
                    leg: 1,
                    to_wp: "WP3".into(),
                    dist_nm: 1.5,
                    brg_deg: 270.0,
                    xte_nm: -0.1,
                }),
            }),
        },
        ToHost::Reply {
            req: ReqId(17),
            result: Ok(Reply::Active {
                route: None,
                points: vec![],
                follow: None,
            }),
        },
        ToHost::Reply {
            req: ReqId(18),
            result: Ok(Reply::Variation { deg_east: -2.5 }),
        },
        ToHost::Cancel {
            plugin: p.clone(),
            job: 9,
        },
        ToHost::Pause,
        ToHost::Resume,
        ToHost::Ping { n: 42 },
        ToHost::Shutdown,
    ];
    for m in to_host {
        round_trip(m);
    }

    let layer = LayerData {
        times: Vec::new(),
        layer: "rings".into(),
        features: vec![
            Feature {
                id: Some("r1".into()),
                details: None,
                role: ColourRole::Primary,
                geometry: Geometry::Polyline {
                    points: vec![pt(0.0, 0.0), pt(0.1, 0.1)],
                    width_mm: 0.5,
                    style: LineStyle::Dash,
                    label: Some("1 nm".into()),
                },
            },
            Feature {
                id: None,
                details: Some("wind".into()),
                role: ColourRole::Ramp3,
                geometry: Geometry::Point {
                    at: pt(0.0, 0.0),
                    symbol: Symbol::Plugin(PluginSymbol::Barb),
                    rotation_deg: 45.0,
                    label: None,
                },
            },
        ],
    };
    let requests = vec![
        Request::Log(LogLine {
            level: LogLevel::Info,
            text: "x".into(),
        }),
        Request::SetLayer(layer.clone()),
        // A time-based layer, whole and in a part.
        Request::SetLayer(LayerData {
            times: vec![
                TimeRange {
                    from_ms: 0,
                    to_ms: 1_000,
                },
                TimeRange {
                    from_ms: -5,
                    to_ms: i64::MAX,
                },
            ],
            ..layer.clone()
        }),
        Request::LayerPart(LayerPart {
            layer: "rings".into(),
            seq: 3,
            features: layer.features.clone(),
            times: vec![
                TimeRange {
                    from_ms: 7,
                    to_ms: 8,
                },
                TimeRange {
                    from_ms: 9,
                    to_ms: 9,
                },
            ],
        }),
        Request::RemoveLayer("rings".into()),
        Request::SetPanel {
            panel: "main".into(),
            tree: small_tree(),
        },
        Request::UpdateNode {
            panel: "main".into(),
            node: small_tree(),
        },
        Request::Notice(Notice {
            title: "Wind".into(),
            text: "25 kn".into(),
            level: Level::Warning,
            sound: false,
        }),
        Request::Propose(DraftProposal {
            data: ProposedData::NewRoute(RouteData {
                name: "Passage".into(),
                points: vec![pt(1.0, 1.0), pt(2.0, 2.0)],
            }),
            note: Some("best".into()),
        }),
        Request::Propose(DraftProposal {
            data: ProposedData::NewTrack(TrackData {
                name: "t".into(),
                points: vec![(5, pt(1.0, 1.0))],
            }),
            note: None,
        }),
        Request::Propose(DraftProposal {
            data: ProposedData::NewNamedRoute(NamedRouteData {
                name: "Atlantic".into(),
                points: vec![
                    RoutePoint {
                        at: pt(1.0, 1.0),
                        name: Some("Start".into()),
                        note: None,
                        eta_ms: Some(1_800_000_000_000),
                    },
                    RoutePoint {
                        at: pt(2.0, 2.0),
                        name: None,
                        note: Some("Horta, stop 12 h".into()),
                        eta_ms: None,
                    },
                ],
            }),
            note: Some("2 days".into()),
        }),
        Request::ReadFix,
        Request::ReadRoutes,
        Request::ReadRoute("r".into()),
        Request::ReadMarksInBox {
            south_deg: 49.0,
            west_deg: -5.0,
            north_deg: 51.0,
            east_deg: -3.0,
            max: 300,
        },
        Request::ReadMark("m1".into()),
        Request::ReadTracks {
            page: 2,
            page_size: 100,
        },
        Request::ReadTrack {
            id: "t1".into(),
            from_utc_ms: Some(1),
            to_utc_ms: None,
            max_points: 500,
        },
        Request::ReadActive { max_points: 1000 },
        Request::ReadVariation(pt(50.0, -4.0)),
        Request::Fetch(FetchRequest {
            method: HttpMethod::Get,
            url: "https://tiles.example.org/a".into(),
            headers: vec![],
            body: vec![],
            to_file: Some("a.bin".into()),
        }),
        Request::PickFile {
            title: "GRIB".into(),
            extensions: vec!["grb2".into()],
        },
        Request::Progress {
            job: 9,
            fraction: Some(0.5),
            text: "half".into(),
        },
    ];
    let mut from_host = vec![
        FromHost::Hello {
            version: PROTOCOL_VERSION,
        },
        FromHost::Loaded {
            plugin: p.clone(),
            offers: offers(),
            compiled: Some(vec![1]),
            tools: vec![AssistTool {
                name: "get".into(),
                description: "Gets a forecast.".into(),
                input_schema: "{}".into(),
                is_job: true,
                uses_network: true,
            }],
        },
        FromHost::LoadFailed {
            plugin: p.clone(),
            text: "bad".into(),
        },
        FromHost::CallDone {
            id: CallId(1),
            result: Ok(CallOutput::Done),
        },
        FromHost::CallDone {
            id: CallId(2),
            result: Ok(CallOutput::Value(Value::Float(1.5))),
        },
        FromHost::CallDone {
            id: CallId(3),
            result: Err("boom".into()),
        },
        FromHost::CallDone {
            id: CallId(4),
            result: Ok(CallOutput::BadLine("too long".into())),
        },
        FromHost::Fault {
            plugin: p.clone(),
            kind: FaultKind::Deadline,
            text: "slow".into(),
        },
        FromHost::Pong { n: 42 },
    ];
    for (i, request) in requests.into_iter().enumerate() {
        from_host.push(FromHost::Request {
            plugin: p.clone(),
            req: ReqId(i as u64),
            request,
        });
    }
    for m in from_host {
        round_trip(m);
    }
}

#[test]
fn refuses_length_over_cap_before_allocating() {
    let mut bytes = (MAX_FRAME_BYTES + 1).to_le_bytes().to_vec();
    bytes.extend_from_slice(&[0u8; 64]);
    let mut cur = Cursor::new(bytes);
    let err = read_frame::<_, ToHost>(&mut cur).unwrap_err();
    assert!(matches!(err, FrameError::TooLarge(16_777_217)), "{err:?}");
    assert_eq!(cur.position(), 4, "must not read past the prefix");
}

#[test]
fn truncated_frame_is_an_error() {
    let mut bytes = 100u32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&[0u8; 10]);
    let err = read_frame::<_, ToHost>(&mut Cursor::new(bytes)).unwrap_err();
    assert!(matches!(err, FrameError::Truncated), "{err:?}");
}

#[test]
fn garbage_is_decode_error() {
    let mut bytes = 20u32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&[0xFF; 20]);
    let err = read_frame::<_, ToHost>(&mut Cursor::new(bytes)).unwrap_err();
    assert!(matches!(err, FrameError::Decode(_)), "{err:?}");
}

/// Send `bytes` (a whole frame) with `n` handles attached, by hand: the
/// protocol crate no longer has a writer that attaches handles. Returns the
/// far ends of socket pairs whose near ends were sent: once the receiver has
/// closed them, reading from a far end gives end-of-file.
fn send_frame_with_handles(a: &UnixStream, bytes: &[u8], n: usize) -> Vec<UnixStream> {
    use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
    use std::io::IoSlice;
    use std::mem::MaybeUninit;
    let mut keep = Vec::new();
    let mut watch = Vec::new();
    for _ in 0..n {
        let (k, w) = UnixStream::pair().unwrap();
        keep.push(k);
        watch.push(w);
    }
    let fds: Vec<_> = keep.iter().map(|k| k.as_fd()).collect();
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(5))];
    let mut anc = SendAncillaryBuffer::new(&mut space);
    assert!(anc.push(SendAncillaryMessage::ScmRights(&fds)));
    sendmsg(a, &[IoSlice::new(bytes)], &mut anc, SendFlags::empty()).unwrap();
    drop(fds);
    drop(keep);
    watch
}

fn frame_bytes<M: serde::Serialize>(m: &M) -> Vec<u8> {
    let body = postcard::to_allocvec(m).unwrap();
    let mut bytes = (body.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(&body);
    bytes
}

fn all_closed(watch: &mut [UnixStream]) {
    for (i, w) in watch.iter_mut().enumerate() {
        // A leaked fd keeps the far end open: the read would block forever,
        // so a timeout turns a leak into a failure.
        w.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut one = [0u8; 1];
        let got = w.read(&mut one);
        assert_eq!(got.as_ref().ok(), Some(&0), "fd {i} not closed: {got:?}");
    }
}

#[test]
fn a_frame_with_handles_is_refused_and_the_handles_closed() {
    for n in [1, 3, 5] {
        let (a, b) = UnixStream::pair().unwrap();
        let mut watch = send_frame_with_handles(&a, &frame_bytes(&load_msg()), n);
        let err = read_frame_no_fds::<ToHost>(&b).unwrap_err();
        assert!(matches!(err, FrameError::UnexpectedFds), "{n}: {err:?}");
        all_closed(&mut watch);
    }
}

#[test]
fn a_measured_read_refuses_handles_too() {
    let (a, b) = UnixStream::pair().unwrap();
    let mut watch = send_frame_with_handles(&a, &frame_bytes(&ToHost::Pause), 2);
    let err = read_frame_no_fds_measured::<ToHost>(&b, MAX_HOST_MSG_COST).unwrap_err();
    assert!(matches!(err, FrameError::UnexpectedFds), "{err:?}");
    all_closed(&mut watch);
}

#[test]
fn a_plain_frame_reads_fine_with_the_no_handles_reader() {
    let (mut a, b) = UnixStream::pair().unwrap();
    write_frame(&mut a, &load_msg()).unwrap();
    assert_eq!(read_frame_no_fds::<ToHost>(&b).unwrap(), load_msg());
}

/// A full part of file data, in each message that carries one.
fn full_part() -> Vec<u8> {
    (0..MAX_FILE_PART_BYTES).map(|i| (i % 251) as u8).collect()
}

#[test]
fn a_full_part_decodes_under_both_sides_budgets() {
    // Host to engine: a write, read the way the engine reads a host's
    // frames (its cap on what one message may cost at its peak).
    let write = FromHost::Request {
        plugin: id("org.example.rings"),
        req: ReqId(1),
        request: Request::Storage(StorageOp::Write {
            name: "tiles/a.bin".into(),
            offset: 0,
            data: full_part(),
        }),
    };
    let (mut a, b) = UnixStream::pair().unwrap();
    let w = write.clone();
    // The pair's buffer is small: write on a thread while the other end reads.
    let t = std::thread::spawn(move || write_frame(&mut a, &w).unwrap());
    let (got, cost): (FromHost, usize) = read_frame_no_fds_measured(&b, MAX_HOST_MSG_COST).unwrap();
    t.join().unwrap();
    assert_eq!(got, write);
    assert!(cost <= MAX_HOST_MSG_COST, "{cost}");
    // The host's own cap on a message it sends must hold a full part too.
    let size = postcard::to_allocvec(&write).unwrap().len();
    assert!(size <= MAX_HOST_MSG_BODY, "{size}");

    // Engine to host: a read's answer, and a picked file's, with no cap
    // given (the host reads under the frame cap and the decode budget).
    for reply in [
        Reply::Bytes(full_part()),
        Reply::Stored(vec![StoredFile {
            name: "a".into(),
            size_bytes: 1,
        }]),
    ] {
        let m = ToHost::Reply {
            req: ReqId(2),
            result: Ok(reply),
        };
        let (mut a, b) = UnixStream::pair().unwrap();
        let m2 = m.clone();
        let t = std::thread::spawn(move || write_frame(&mut a, &m2).unwrap());
        let got: ToHost = read_frame_no_fds(&b).unwrap();
        t.join().unwrap();
        assert_eq!(got, m);
    }
    let picked_read = Request::PickedRead {
        pick: 1,
        offset: u64::MAX,
        len: MAX_FILE_PART_BYTES as u32,
    };
    round_trip(FromHost::Request {
        plugin: id("org.example.rings"),
        req: ReqId(3),
        request: picked_read,
    });
}

#[test]
fn more_than_a_part_of_data_is_a_decode_error() {
    let too_big = vec![7u8; MAX_FILE_PART_BYTES + 1];
    let write = FromHost::Request {
        plugin: id("org.example.rings"),
        req: ReqId(1),
        request: Request::Storage(StorageOp::Write {
            name: "a".into(),
            offset: 0,
            data: too_big.clone(),
        }),
    };
    let mut buf = Vec::new();
    write_frame(&mut buf, &write).unwrap();
    let err = read_frame::<_, FromHost>(&mut Cursor::new(buf)).unwrap_err();
    assert!(matches!(err, FrameError::Decode(_)), "{err:?}");
    let mut buf = Vec::new();
    write_frame(
        &mut buf,
        &ToHost::Reply {
            req: ReqId(1),
            result: Ok(Reply::Bytes(too_big)),
        },
    )
    .unwrap();
    let err = read_frame::<_, ToHost>(&mut Cursor::new(buf)).unwrap_err();
    assert!(matches!(err, FrameError::Decode(_)), "{err:?}");
    // A name past what the wire takes is refused too.
    let long = FromHost::Request {
        plugin: id("org.example.rings"),
        req: ReqId(1),
        request: Request::Storage(StorageOp::Size {
            name: "x".repeat(MAX_STORAGE_NAME_WIRE + 1),
        }),
    };
    let mut buf = Vec::new();
    write_frame(&mut buf, &long).unwrap();
    let err = read_frame::<_, FromHost>(&mut Cursor::new(buf)).unwrap_err();
    assert!(matches!(err, FrameError::Decode(_)), "{err:?}");
}

#[test]
fn every_storage_and_picked_message_round_trips() {
    let from_host = |request| FromHost::Request {
        plugin: id("org.example.rings"),
        req: ReqId(5),
        request,
    };
    for op in [
        StorageOp::Read {
            name: "a/b.bin".into(),
            offset: 7,
            len: 100,
        },
        StorageOp::Write {
            name: "a".into(),
            offset: 0,
            data: vec![1, 2, 3],
        },
        StorageOp::SetSize {
            name: "a".into(),
            size_bytes: 10,
        },
        StorageOp::Size { name: "a".into() },
        StorageOp::List,
        StorageOp::Remove { name: "a".into() },
        StorageOp::Rename {
            from: "a".into(),
            to: "b".into(),
        },
    ] {
        round_trip(from_host(Request::Storage(op)));
    }
    round_trip(from_host(Request::PickedRead {
        pick: 9,
        offset: 0,
        len: 10,
    }));
    round_trip(from_host(Request::PickedClose { pick: 9 }));
    for r in [
        Reply::Bytes(vec![]),
        Reply::Bytes(vec![0, 255]),
        Reply::Size(None),
        Reply::Size(Some(3)),
        Reply::Stored(vec![]),
        Reply::Stored(vec![
            StoredFile {
                name: "a".into(),
                size_bytes: 1,
            },
            StoredFile {
                name: "b/c".into(),
                size_bytes: 0,
            },
        ]),
        Reply::Picked {
            pick: 1,
            name: "x.kap".into(),
            size_bytes: 0,
        },
    ] {
        round_trip(ToHost::Reply {
            req: ReqId(1),
            result: Ok(r),
        });
    }
}

fn chain(levels: usize) -> UiNode {
    let mut node = UiNode::new("leaf", UiKind::Divider, vec![]);
    for _ in 0..levels {
        node = UiNode::new("n", UiKind::Column, vec![node]);
    }
    node
}

#[test]
fn deep_tree_depth_is_iterative() {
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            let t = chain(100_000);
            assert_eq!(tree_depth(&t), 17);
            // Shallow trees give their real depth.
            assert_eq!(tree_depth(&small_tree()), 3);
            assert_eq!(tree_depth(&UiNode::new("x", UiKind::Divider, vec![])), 1);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn deep_tree_is_refused_on_decode_without_overflow() {
    // A hostile deep tree is refused while decoding, without recursion.
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            let t = chain(20_000);
            let mut buf = Vec::new();
            write_frame(
                &mut buf,
                &Request::SetPanel {
                    panel: "p".into(),
                    tree: t,
                },
            )
            .unwrap();
            let err = read_frame::<_, Request>(&mut Cursor::new(buf)).unwrap_err();
            assert!(matches!(err, FrameError::Decode(_)), "{err:?}");
        })
        .unwrap()
        .join()
        .unwrap();
}

fn tree_round_trip(t: UiNode) -> Result<UiNode, FrameError> {
    let mut buf = Vec::new();
    write_frame(&mut buf, &t).unwrap();
    read_frame(&mut Cursor::new(buf))
}

fn wide(nodes: usize) -> UiNode {
    let kids = (1..nodes)
        .map(|i| UiNode::new(format!("c{i}"), UiKind::Divider, vec![]))
        .collect();
    UiNode::new("root", UiKind::Column, kids)
}

#[test]
fn panel_node_cap_is_enforced_on_decode() {
    assert_eq!(MAX_PANEL_NODES, 2000);
    let ok = tree_round_trip(wide(2000)).expect("2,000 nodes is allowed");
    assert_eq!(ok.children.len(), 1999);
    let err = tree_round_trip(wide(2001)).unwrap_err();
    assert!(matches!(err, FrameError::Decode(_)), "{err:?}");
}

#[test]
fn panel_depth_cap_is_enforced_on_decode() {
    assert_eq!(MAX_PANEL_DEPTH, 16);
    // chain(15) is 16 levels deep, chain(16) is 17.
    let ok = tree_round_trip(chain(15)).expect("depth 16 is allowed");
    assert_eq!(tree_depth(&ok), 16);
    let err = tree_round_trip(chain(16)).unwrap_err();
    assert!(matches!(err, FrameError::Decode(_)), "{err:?}");
}

#[test]
fn bad_tree_shapes_are_decode_errors() {
    // child_count claims more children than there are nodes.
    type Element = (String, UiKind, u32, Option<String>, Vec<(String, String)>);
    let flat: Vec<Element> = vec![("a".into(), UiKind::Column, 2, None, vec![])];
    let body = postcard::to_allocvec(&flat).unwrap();
    let mut bytes = (body.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(&body);
    let err = read_frame::<_, UiNode>(&mut Cursor::new(bytes)).unwrap_err();
    assert!(matches!(err, FrameError::Decode(_)), "{err:?}");
}

#[test]
fn trailing_bytes_are_decode_error() {
    let mut body = postcard::to_allocvec(&ToHost::Pause).unwrap();
    body.push(0);
    let mut bytes = (body.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(&body);
    let err = read_frame::<_, ToHost>(&mut Cursor::new(bytes)).unwrap_err();
    assert!(matches!(err, FrameError::Decode(_)), "{err:?}");
}

/// Bytes are written in one step but look exactly like a `Vec<u8>` on the
/// wire (length, then the bytes), so both ends may use either form.
#[test]
fn byte_fields_keep_the_vec_wire_form() {
    let m = FromHost::Loaded {
        plugin: id("p"),
        offers: Offers {
            layers: vec![],
            panels: vec![],
            commands: vec![],
            settings_schema: None,
            wants: vec![],
        },
        compiled: Some(vec![9, 8, 7]),
        tools: Vec::new(),
    };
    let mut buf = Vec::new();
    write_frame(&mut buf, &m).expect("write");
    // ... Some(1), length 3, the bytes, and the empty list of tools.
    assert_eq!(&buf[buf.len() - 6..], &[1, 3, 9, 8, 7, 0]);
    let none = FromHost::Loaded {
        plugin: id("p"),
        offers: Offers {
            layers: vec![],
            panels: vec![],
            commands: vec![],
            settings_schema: None,
            wants: vec![],
        },
        compiled: None,
        tools: Vec::new(),
    };
    round_trip(m);
    round_trip(none);
    // And the old form decodes: a plain Vec<u8> is the same bytes.
    let old = postcard::to_allocvec(&Some(vec![9u8, 8, 7])).unwrap();
    assert_eq!(old, vec![1, 3, 9, 8, 7]);
}

#[test]
fn measured_read_counts_what_the_decoder_charged() {
    // A small message uses about its wire size.
    let (a, mut b) = UnixStream::pair().unwrap();
    let small = FromHost::Pong { n: 7 };
    write_frame(&mut b, &small).unwrap();
    let (m, mem): (FromHost, usize) = read_frame_no_fds_measured(&a, usize::MAX).unwrap();
    assert_eq!(m, small);
    assert!((1..64).contains(&mem), "{mem}");

    // 50,000 empty polylines: tiny on the wire, but one `Feature` each in
    // memory. The measure must include them.
    let features: Vec<Feature> = (0..50_000)
        .map(|_| Feature {
            id: None,
            details: None,
            role: ColourRole::Primary,
            geometry: Geometry::Polyline {
                points: vec![],
                width_mm: 0.3,
                style: LineStyle::Solid,
                label: None,
            },
        })
        .collect();
    let big = FromHost::Request {
        plugin: id("org.a"),
        req: ReqId(1),
        request: Request::SetLayer(LayerData {
            times: Vec::new(),
            layer: "ring".into(),
            features,
        }),
    };
    let mut wire = Vec::new();
    write_frame(&mut wire, &big).unwrap();
    let writer = std::thread::spawn(move || {
        b.write_all(&wire).unwrap();
        wire.len()
    });
    let (_, mem): (FromHost, usize) = read_frame_no_fds_measured(&a, usize::MAX).unwrap();
    let wire_len = writer.join().unwrap();
    assert!(
        mem >= wire_len - 4 + 50_000 * std::mem::size_of::<Feature>(),
        "{mem} for a frame of {wire_len}"
    );
}

#[test]
fn measured_read_refuses_what_would_cost_more_than_the_cap() {
    let features: Vec<Feature> = (0..50_000)
        .map(|_| Feature {
            id: None,
            details: None,
            role: ColourRole::Primary,
            geometry: Geometry::Polyline {
                points: vec![],
                width_mm: 0.3,
                style: LineStyle::Solid,
                label: None,
            },
        })
        .collect();
    let big = FromHost::Request {
        plugin: id("org.a"),
        req: ReqId(1),
        request: Request::SetLayer(LayerData {
            times: Vec::new(),
            layer: "ring".into(),
            features,
        }),
    };
    // Decoded cost is about 6 MB: a 4 MiB cap stops the decode (`Decode`).
    let (a, mut b) = UnixStream::pair().unwrap();
    let mut wire = Vec::new();
    write_frame(&mut wire, &big).unwrap();
    let writer = std::thread::spawn(move || {
        let _ = b.write_all(&wire);
    });
    let r: Result<(FromHost, usize), _> = read_frame_no_fds_measured(&a, 4 << 20);
    assert!(matches!(r, Err(FrameError::Decode(_))), "{r:?}");
    drop(a);
    writer.join().unwrap();

    // A body bigger than the cap is refused before it is read (`TooLarge`).
    let (a, mut b) = UnixStream::pair().unwrap();
    b.write_all(&(3u32 << 20).to_le_bytes()).unwrap();
    let r: Result<(FromHost, usize), _> = read_frame_no_fds_measured(&a, 4 << 20);
    assert!(matches!(r, Err(FrameError::TooLarge(_))), "{r:?}");
}

#[test]
fn measured_read_counts_strings_copied_out_of_the_body() {
    // A 3.5 MiB string: nothing is charged for it, but the decode peak is the
    // body plus the copy, so a 4 MiB cap refuses it and a 8 MiB cap takes it.
    let m = FromHost::LoadFailed {
        plugin: id("org.a"),
        text: "x".repeat(3_500_000),
    };
    let mut wire = Vec::new();
    write_frame(&mut wire, &m).unwrap();
    for (cap, ok) in [(4usize << 20, false), (8 << 20, true)] {
        let (a, mut b) = UnixStream::pair().unwrap();
        let w = wire.clone();
        let writer = std::thread::spawn(move || {
            let _ = b.write_all(&w);
        });
        let r: Result<(FromHost, usize), _> = read_frame_no_fds_measured(&a, cap);
        assert_eq!(r.is_ok(), ok, "cap {cap}: {r:?}");
        drop(a);
        writer.join().unwrap();
    }
}

// ---- the cases added before the 1.0 freeze (plan Task 21)

fn box_(s: f64, w: f64, n: f64, e: f64) -> GeoBox {
    GeoBox {
        south_deg: s,
        west_deg: w,
        north_deg: n,
        east_deg: e,
    }
}

#[test]
fn every_new_case_round_trips() {
    for p in [Permission::FieldsRead, Permission::ChartQuery] {
        round_trip(p);
    }
    for k in [EventKind::ChartTime, EventKind::FieldsChanged] {
        round_trip(k);
    }
    for q in [
        Quantity::AngleRelDeg,
        Quantity::HeightM,
        Quantity::RainMmH,
        Quantity::Percent,
        Quantity::SpeedMps,
        Quantity::TimeUtc,
        Quantity::DurationMin,
        Quantity::VolumeL,
        Quantity::FlowLH,
    ] {
        round_trip(q);
        round_trip(UiKind::Value {
            label: "v".into(),
            number: 1.5,
            quantity: q,
        });
    }
    // A box that crosses 180 degrees (west is east of east) is legal.
    for b in [box_(-1.0, 179.0, 1.0, -179.0), box_(10.0, -5.0, 12.0, -3.0)] {
        round_trip(UiAction::SetArea(b));
        round_trip(UiKind::Area {
            label: "Where".into(),
            at: Some(b),
        });
    }
    round_trip(UiKind::Area {
        label: "Where".into(),
        at: None,
    });
    round_trip(UiKind::DataTable {
        columns: vec!["a".into(), "b".into(), "c".into(), "d".into()],
        rows: vec![vec![
            Cell::Number(12.5, Quantity::SpeedMps),
            Cell::Time(1_700_000_000_000),
            Cell::Position(pt(50.0, -4.0)),
            Cell::Text("x".into()),
        ]],
    });
    round_trip(UiKind::DataChart {
        kind: ChartKind::Line,
        x: Axis::Time,
        y: Quantity::HeightM,
        series: vec![Series {
            name: "tide".into(),
            points: vec![(0.0, 1.0), (1.0, 2.0)],
        }],
    });
    // A whole panel with the new widgets, and the reserved services.
    round_trip(Request::SetPanel {
        panel: "main".into(),
        tree: UiNode::new(
            "r",
            UiKind::Column,
            vec![UiNode::new(
                "a",
                UiKind::Area {
                    label: "Box".into(),
                    at: None,
                },
                vec![],
            )],
        ),
    });
}

#[test]
fn time_events_round_trip_including_field_replaced() {
    for e in [
        TimeEvent::ChartTimeChanged(1_700_000_000_000),
        TimeEvent::ChartTimeNow,
        TimeEvent::FieldDropped("wind".into()),
        TimeEvent::FieldReplaced("wind".into()),
        TimeEvent::FieldsChanged,
    ] {
        round_trip(e.clone());
        // Sent to a plugin as a call: the case goes at the end of `Call`.
        let call = Call::TimeEvent(e);
        assert_eq!(postcard::to_allocvec(&call).unwrap()[0], 5);
        round_trip(ToHost::Call {
            id: CallId(9),
            plugin: PluginId("org.a".into()),
            call,
        });
    }
}

#[test]
fn existing_encodings_do_not_change() {
    // New cases go at the end of each enum, so what was already sent keeps
    // its bytes (postcard writes the case number).
    assert_eq!(postcard::to_allocvec(&Permission::Network).unwrap(), [5]);
    assert_eq!(postcard::to_allocvec(&Permission::FieldsRead).unwrap(), [6]);
    assert_eq!(postcard::to_allocvec(&Permission::ChartQuery).unwrap(), [7]);
    assert_eq!(postcard::to_allocvec(&EventKind::DraftResult).unwrap(), [7]);
    assert_eq!(postcard::to_allocvec(&EventKind::ChartTime).unwrap(), [8]);
    assert_eq!(postcard::to_allocvec(&Quantity::Count).unwrap(), [7]);
    assert_eq!(postcard::to_allocvec(&Quantity::AngleRelDeg).unwrap(), [8]);
    assert_eq!(postcard::to_allocvec(&Quantity::FlowLH).unwrap(), [16]);
    // Protocol 3 dropped `SetFile` (it sat before `SetArea`), so `SetArea`
    // moved from 8 to 7.
    assert_eq!(
        postcard::to_allocvec(&UiAction::SetArea(box_(0.0, 0.0, 0.0, 0.0))).unwrap()[0],
        7
    );
    assert_eq!(
        postcard::to_allocvec(&UiKind::Button {
            label: String::new(),
            style: ButtonStyle::Normal
        })
        .unwrap()[0],
        18
    );
    assert_eq!(
        postcard::to_allocvec(&UiKind::Area {
            label: String::new(),
            at: None
        })
        .unwrap()[0],
        19
    );
}

#[test]
fn data_table_limits_hold_on_decode() {
    let table = |rows: usize, cols: usize| UiKind::DataTable {
        columns: vec![],
        rows: vec![vec![Cell::Time(0); cols]; rows],
    };
    let tree = |k: UiKind| UiNode::new("t", k, vec![]);
    let ok = tree(table(MAX_TABLE_ROWS, 4));
    let mut buf = Vec::new();
    write_frame(&mut buf, &ok).unwrap();
    assert!(read_frame::<_, UiNode>(&mut Cursor::new(buf)).is_ok());
    for bad in [
        table(MAX_TABLE_ROWS + 1, 4),
        table(2, MAX_TABLE_COLUMNS + 1),
    ] {
        let mut buf = Vec::new();
        write_frame(&mut buf, &tree(bad)).unwrap();
        assert!(matches!(
            read_frame::<_, UiNode>(&mut Cursor::new(buf)),
            Err(FrameError::Decode(_))
        ));
    }
}

#[test]
fn every_permission_and_event_kind_fits_the_caps() {
    // A plugin granted everything and wanting every event must decode: the
    // caps (16) leave room for the cases added before 1.0.
    let all_perms = vec![
        Permission::Position,
        Permission::RoutesRead,
        Permission::Notices,
        Permission::Propose,
        Permission::Files,
        Permission::Network,
        Permission::FieldsRead,
        Permission::ChartQuery,
    ];
    let all_wants = vec![
        EventKind::Fix,
        EventKind::ActiveRoute,
        EventKind::Follow,
        EventKind::ColourMode,
        EventKind::SettingsChanged,
        EventKind::Paused,
        EventKind::Resumed,
        EventKind::DraftResult,
        EventKind::ChartTime,
        EventKind::FieldsChanged,
    ];
    assert!(all_perms.len() <= MAX_PERMISSIONS && all_wants.len() <= MAX_WANTS);
    let ToHost::Load {
        plugin,
        wasm,
        compiled,
        limits,
        first_run,
        settings_json,
        ..
    } = load_msg()
    else {
        unreachable!()
    };
    round_trip(ToHost::Load {
        plugin,
        wasm,
        compiled,
        limits,
        first_run,
        settings_json,
        permissions: all_perms,
    });
    let mut o = offers();
    o.wants = all_wants;
    round_trip(FromHost::Loaded {
        plugin: id("org.example.rings"),
        offers: o,
        compiled: None,
        tools: Vec::new(),
    });
}
