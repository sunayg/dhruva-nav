// SPDX-License-Identifier: GPL-3.0-or-later

//! Meaning-level checks on what the host sends (spec §6.7).
//!
//! Decoding (`dhruva-plugin-protocol`) already bounds sizes: wire size,
//! collection counts, panel node count and depth. These checks are about
//! meaning: who a message is from, finite numbers, ranges, strings that have
//! no wire limit. A failed check on a message the host sends unasked, or on
//! `check()` of a plugin's reply, means the host sent a bad message: it is
//! killed and the plugin the message names gets a strike. A bad *value* in a
//! plugin's own request (`request_data()`) is not a strike: the plugin is told
//! `invalid-input` and nobody is stopped.
//!
//! Nothing here recurses on a panel tree, and the depth is checked before
//! the tree is walked, sized or formatted (`UiNode`'s derived `Clone`,
//! `Debug` and `PartialEq` recurse).

use dhruva_plugin_protocol::{
    FromHost, GeoBox, Geometry, MAX_FEATURE_POINTS, MAX_PANEL_DEPTH, MAX_PANEL_NODES,
    MAX_TABLE_COLUMNS, MAX_TABLE_ROWS, Offers, PluginId, Request, UiKind, UiNode, tree_depth,
};

/// Why a message was refused (text for the log).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid(pub String);

/// Longest id (layer, panel, node, command, plugin), in bytes.
pub const MAX_ID_BYTES: usize = dhruva_plugin_protocol::MAX_ID_BYTES;
/// Longest label or name, in chars.
pub const MAX_LABEL_CHARS: usize = dhruva_plugin_protocol::MAX_LABEL_CHARS;
/// Longest object-sheet detail text, in chars.
pub const MAX_DETAILS_CHARS: usize = 1000;
/// Most text kept from a log line, a fault or a failure text, in chars.
pub const MAX_TEXT_CHARS: usize = 1000;
/// A draft's note (spec §9.5).
pub const MAX_NOTE_CHARS: usize = 300;
/// Encoded size of one panel (spec §6.6).
pub const MAX_PANEL_BYTES: usize = 256 * 1024;
/// Longest URL a plugin may ask for.
pub const MAX_URL_BYTES: usize = dhruva_plugin_protocol::MAX_URL_BYTES;

type R = Result<(), Invalid>;

fn bad(text: impl Into<String>) -> R {
    Err(Invalid(text.into()))
}

/// Check one message from the host. `owner_of` says whether a plugin id is
/// one this host was given.
pub fn check(msg: &FromHost, owner_of: impl Fn(&PluginId) -> bool) -> R {
    let owner = |p: &PluginId| -> R {
        if p.0.is_empty() || p.0.len() > MAX_ID_BYTES {
            return bad("plugin id has a bad length");
        }
        if !owner_of(p) {
            return bad("message names a plugin this host does not run");
        }
        Ok(())
    };
    match msg {
        FromHost::Hello { .. } | FromHost::Pong { .. } | FromHost::CallDone { .. } => Ok(()),
        // The strings of the offers are the plugin's: `offers_data`.
        FromHost::Loaded { plugin, .. } => owner(plugin),
        FromHost::LoadFailed { plugin, .. } | FromHost::Fault { plugin, .. } => owner(plugin),
        FromHost::Request {
            plugin, request, ..
        } => {
            owner(plugin)?;
            check_request(request)
        }
    }
}

/// A box the person draws: finite, on the globe, south not above north.
/// West above east is fine: the box crosses 180 degrees.
pub fn geo_box(b: &GeoBox, what: &str) -> R {
    dhruva_plugin_protocol::check_box(b, what).map_err(Invalid)
}

/// The ids and names a plugin offers in `Loaded`. A bad one stops that
/// plugin's load (no strike); the host is not touched.
pub fn offers_data(o: &Offers) -> R {
    dhruva_plugin_protocol::check_offer_strings(o).map_err(Invalid)?;
    for reserved in [
        super::chart_buttons::BUTTONS_PANEL,
        super::place_buttons::PLACE_PANEL,
    ] {
        if o.panels.iter().any(|p| p.id == reserved) {
            return Err(Invalid(format!("a panel may not be named {reserved}")));
        }
    }
    Ok(())
}

/// What a working host never sends: counts and sizes the host holds to
/// itself. The strings a plugin chooses (ids, URLs, titles) are
/// `request_data`'s: one message refused.
fn check_request(r: &Request) -> R {
    match r {
        Request::SetLayer(d) => check_features_shape(&d.features),
        Request::LayerPart(d) => check_features_shape(&d.features),
        Request::SetPanel { tree, .. } => check_tree(tree),
        Request::UpdateNode { node, .. } => check_tree(node),
        _ => Ok(()),
    }
}

fn check_features_shape(features: &[dhruva_plugin_protocol::Feature]) -> R {
    if features.len() > dhruva_plugin_protocol::MAX_FEATURES {
        return bad("too many features");
    }
    for f in features {
        let n = match &f.geometry {
            Geometry::Polyline { points, .. } | Geometry::Polygon { points, .. } => points.len(),
            Geometry::Point { .. } | Geometry::Text { .. } => 0,
        };
        if n > MAX_FEATURE_POINTS {
            return bad("too many points in a feature");
        }
    }
    Ok(())
}

/// A panel tree: depth first, before anything walks it.
fn check_tree(root: &UiNode) -> R {
    if tree_depth(root) > MAX_PANEL_DEPTH {
        return bad("panel is too deep");
    }
    let mut count = 0usize;
    let mut todo = vec![root];
    while let Some(n) = todo.pop() {
        count += 1;
        if count > MAX_PANEL_NODES {
            return bad("panel has too many nodes");
        }
        check_kind(&n.kind)?;
        todo.extend(n.children.iter());
    }
    // The 256 KiB limit is not checked here: a panel over it is the plugin's
    // doing (the host does not stop it), so `panels.rs` refuses it with a
    // strike instead of killing the host for everyone.
    Ok(())
}

/// The limits of one widget that the decoder also holds (counts). What is
/// *in* a widget is `request_data`: bad data refuses the message, it does not
/// stop the host.
fn check_kind(k: &UiKind) -> R {
    if let UiKind::DataTable { columns, rows } = k {
        // The decoder already stops these; they are checked again so a
        // tree built another way is held to the same limits.
        if rows.len() > MAX_TABLE_ROWS {
            return bad("data table has too many rows");
        }
        if columns.len() > MAX_TABLE_COLUMNS || rows.iter().any(|r| r.len() > MAX_TABLE_COLUMNS) {
            return bad("data table has too many columns");
        }
    }
    Ok(())
}

/// Bad values in a request the host sent: a panel with a number that is not
/// finite, a position off the globe, a bad box or a progress outside 0 to 1;
/// a variation, marks-in-box or progress request with such a value. Run
/// after `check`. The plugin that made it is told `invalid-input`; nobody is
/// struck and the host is not stopped (the host refuses such data first;
/// this is the second wall for a host that did not). Times in a panel are
/// left to the app, which shows "—" for one it cannot show; the ETAs of a
/// route draft with named points must be in 1970 to 9999, as they are saved
/// and shown as a person's arrival times.
pub fn request_data(request: &Request) -> R {
    use dhruva_plugin_protocol as p;
    match request {
        Request::SetPanel {
            panel, tree: root, ..
        }
        | Request::UpdateNode {
            panel, node: root, ..
        } => {
            p::check_id(panel, "panel").map_err(Invalid)?;
            let mut todo = vec![root];
            while let Some(n) = todo.pop() {
                p::check_id(&n.id, "node").map_err(Invalid)?;
                p::kind_numbers(&n.kind).map_err(Invalid)?;
                todo.extend(n.children.iter());
            }
            Ok(())
        }
        // A time-based layer has a range for each feature. A bad range is
        // not refused here: that feature is left out and counted (as one
        // with a bad coordinate is), and the rest of the layer is kept.
        Request::SetLayer(d) => p::check_id(&d.layer, "layer")
            .and_then(|()| p::check_layer_times(d.features.len(), d.times.len()))
            .map_err(Invalid),
        Request::LayerPart(d) => p::check_id(&d.layer, "layer")
            .and_then(|()| p::check_layer_times(d.features.len(), d.times.len()))
            .map_err(Invalid),
        Request::LayerCommit { layer, .. } | Request::RemoveLayer(layer) => {
            p::check_id(layer, "layer").map_err(Invalid)
        }
        Request::ReadRoute(s) | Request::ReadMark(s) => p::check_short_id(s, "id").map_err(Invalid),
        // The other kinds of proposal are checked when the draft is built
        // (`drafts::build`); a route with named points has times, and a bad
        // one refuses that message only.
        Request::Propose(d) => match &d.data {
            p::ProposedData::NewNamedRoute(r) => p::check_named_route(r).map_err(Invalid),
            _ => Ok(()),
        },
        Request::ReadTrack { id, .. } => p::check_short_id(id, "track id").map_err(Invalid),
        Request::Fetch(f) => p::check_fetch(f).map_err(Invalid),
        Request::PickFile { title, extensions } => {
            p::check_pick_file(title, extensions).map_err(Invalid)
        }
        Request::ReadVariation(at) => {
            dhruva_plugin_protocol::check_position(at, "position").map_err(Invalid)
        }
        Request::ReadMarksInBox {
            south_deg,
            west_deg,
            north_deg,
            east_deg,
            ..
        } => dhruva_plugin_protocol::check_corners(
            *south_deg, *west_deg, *north_deg, *east_deg, "box",
        )
        .map_err(Invalid),
        Request::Progress {
            fraction: Some(f), ..
        } => {
            // The host clamps a float overshoot of 1e-6; the engine takes
            // only what is in range.
            if (0.0..=1.0).contains(f) {
                Ok(())
            } else {
                bad("progress is outside 0 to 1 or not a number")
            }
        }
        _ => Ok(()),
    }
}

/// At most `max` chars of `s`, cut on a char boundary, with control
/// characters (other than newline) replaced by a space. Use it on every
/// string from a plugin that has no wire limit before it is stored or shown.
pub fn clip(s: &str, max: usize) -> String {
    s.chars()
        .take(max)
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_plugin_protocol::*;
    use dhruva_plugin_protocol::{MAX_ID_BYTES, MAX_LABEL_CHARS};

    fn me() -> PluginId {
        PluginId("org.a".into())
    }
    fn owns(p: &PluginId) -> bool {
        p.0 == "org.a"
    }
    fn req(request: Request) -> FromHost {
        FromHost::Request {
            plugin: me(),
            req: ReqId(1),
            request,
        }
    }
    fn ll(lat: f64, lon: f64) -> LatLon {
        LatLon {
            lat_deg: lat,
            lon_deg: lon,
        }
    }
    fn layer(geometry: Geometry) -> Request {
        Request::SetLayer(LayerData {
            times: Vec::new(),
            layer: "ring".into(),
            features: vec![Feature {
                id: None,
                details: None,
                role: ColourRole::Primary,
                geometry,
            }],
        })
    }
    fn line(points: Vec<LatLon>) -> Geometry {
        Geometry::Polyline {
            points,
            width_mm: 0.3,
            style: LineStyle::Solid,
            label: None,
        }
    }
    fn refused(m: &FromHost) -> bool {
        check(m, owns).is_err()
    }
    /// Passes `check` (the host is not stopped) but `request_data` refuses it
    /// (that one message is answered `invalid-input`).
    fn data_refused(m: &FromHost) -> bool {
        match m {
            FromHost::Request { request, .. } => {
                check(m, owns).is_ok() && request_data(request).is_err()
            }
            _ => false,
        }
    }

    #[test]
    fn plain_messages_pass() {
        assert!(check(&FromHost::Hello { version: 1 }, owns).is_ok());
        assert!(check(&FromHost::Pong { n: 3 }, owns).is_ok());
        assert!(
            check(
                &FromHost::CallDone {
                    id: CallId(1),
                    result: Ok(CallOutput::Done)
                },
                owns
            )
            .is_ok()
        );
        assert!(check(&req(Request::ReadFix), owns).is_ok());
        assert!(
            check(
                &req(layer(line(vec![ll(1.0, 2.0), ll(-90.0, 180.0)]))),
                owns
            )
            .is_ok()
        );
    }

    #[test]
    fn only_a_plugin_this_host_runs_may_speak() {
        let other = PluginId("org.other".into());
        assert!(refused(&FromHost::Request {
            plugin: other.clone(),
            req: ReqId(1),
            request: Request::ReadFix
        }));
        assert!(refused(&FromHost::Loaded {
            plugin: other.clone(),
            offers: Offers {
                layers: vec![],
                panels: vec![],
                commands: vec![],
                settings_schema: None,
                wants: vec![]
            },
            compiled: None
        }));
        assert!(refused(&FromHost::LoadFailed {
            plugin: other.clone(),
            text: String::new()
        }));
        assert!(refused(&FromHost::Fault {
            plugin: other,
            kind: FaultKind::Trap,
            text: String::new()
        }));
        assert!(refused(&FromHost::Request {
            plugin: PluginId(String::new()),
            req: ReqId(1),
            request: Request::ReadFix
        }));
    }

    #[test]
    fn layers_with_bad_numbers_are_not_a_bad_message() {
        // Task 14: a bad number loses its feature in `layers.rs`; it does not
        // kill the host or strike the plugin.
        for bad in [f64::NAN, f64::INFINITY, 91.0, -91.0] {
            assert!(!refused(&req(layer(line(vec![ll(bad, 0.0)])))), "{bad}");
        }
        for bad in [f64::NAN, f64::NEG_INFINITY, 181.0] {
            assert!(!refused(&req(layer(line(vec![ll(0.0, bad)])))), "{bad}");
        }
        assert!(!refused(&req(layer(Geometry::Point {
            at: ll(f64::NAN, 0.0),
            symbol: Symbol::Plugin(PluginSymbol::Dot),
            rotation_deg: 0.0,
            label: None
        }))));
        assert!(!refused(&req(layer(Geometry::Point {
            at: ll(0.0, 0.0),
            symbol: Symbol::Plugin(PluginSymbol::Dot),
            rotation_deg: f32::NAN,
            label: None
        }))));
        assert!(!refused(&req(layer(Geometry::Text {
            at: ll(0.0, f64::INFINITY),
            text: "x".into()
        }))));
        assert!(!refused(&req(layer(Geometry::Polygon {
            points: vec![ll(0.0, 0.0), ll(1.0, f64::NAN)],
            width_mm: 0.3,
            style: LineStyle::Solid,
            fill_alpha: 10
        }))));
        assert!(!refused(&req(layer(Geometry::Polyline {
            points: vec![ll(0.0, 0.0)],
            width_mm: f32::NAN,
            style: LineStyle::Solid,
            label: None
        }))));
    }

    #[test]
    fn too_many_points_in_a_feature_are_refused() {
        let pts = vec![ll(1.0, 1.0); MAX_FEATURE_POINTS + 1];
        assert!(refused(&req(layer(line(pts)))));
    }

    #[test]
    fn ids_and_labels_have_limits() {
        let bad_layer = |id: &str| {
            req(Request::SetLayer(LayerData {
                times: Vec::new(),
                layer: id.into(),
                features: vec![],
            }))
        };
        assert!(check(&bad_layer("ring"), owns).is_ok());
        assert!(!data_refused(&bad_layer("ring")));
        // A bad id the plugin chose refuses that one message: it is not a
        // message a working host could not send, so the host is not stopped.
        for id in ["", &"x".repeat(MAX_ID_BYTES + 1), "a\u{0}b", "a\nb"] {
            assert!(!refused(&bad_layer(id)), "{id:?}");
            assert!(data_refused(&bad_layer(id)), "{id:?}");
            assert!(data_refused(&req(Request::RemoveLayer(id.into()))));
            assert!(data_refused(&req(Request::LayerCommit {
                layer: id.into(),
                parts: 1
            })));
            assert!(data_refused(&req(Request::LayerPart(LayerPart {
                times: Vec::new(),
                layer: id.into(),
                seq: 0,
                features: vec![]
            }))));
            let tree = UiNode::new("n", UiKind::Divider, vec![]);
            assert!(data_refused(&req(Request::SetPanel {
                panel: id.into(),
                tree
            })));
        }
        // An empty or bad node id, deep in a tree.
        let with_id = |id: &str| {
            panel(UiNode::new(
                "root",
                UiKind::Column,
                vec![UiNode::new(id, UiKind::Divider, vec![])],
            ))
        };
        assert!(!data_refused(&with_id("ok")));
        for id in ["", "a\tb", &"n".repeat(129)] {
            assert!(!refused(&with_id(id)));
            assert!(data_refused(&with_id(id)));
        }
        // Read ids.
        let long = "x".repeat(129);
        assert!(data_refused(&req(Request::ReadRoute(long.clone()))));
        assert!(data_refused(&req(Request::ReadMark(long.clone()))));
        assert!(!refused(&req(Request::ReadMark(long))));
        // Offers: a control character or a long id stops that plugin's load,
        // not the host.
        let offers = |layer: &str| Offers {
            layers: vec![LayerInfo {
                id: layer.into(),
                name: "L".into(),
            }],
            panels: vec![],
            commands: vec![],
            settings_schema: None,
            wants: vec![],
        };
        assert!(offers_data(&offers("ring")).is_ok());
        for bad in ["", "r\u{7}g", &"r".repeat(129)] {
            assert!(offers_data(&offers(bad)).is_err());
            let loaded = FromHost::Loaded {
                plugin: me(),
                offers: offers(bad),
                compiled: None,
            };
            assert!(!refused(&loaded), "check() leaves it to offers_data");
        }
        let long_label = req(layer(Geometry::Polyline {
            points: vec![ll(0.0, 0.0)],
            width_mm: 0.3,
            style: LineStyle::Solid,
            label: Some("x".repeat(MAX_LABEL_CHARS + 1)),
        }));
        // Cut to 100 chars by `layers.rs`, not a reason to kill the host.
        assert!(!refused(&long_label));
    }

    fn chain(depth: usize) -> UiNode {
        // Built bottom up; `UiNode`'s drop is iterative, so this is safe.
        let mut n = UiNode::new("n", UiKind::Column, vec![]);
        for _ in 1..depth {
            n = UiNode::new("n", UiKind::Column, vec![n]);
        }
        n
    }
    fn panel(tree: UiNode) -> FromHost {
        req(Request::SetPanel {
            panel: "main".into(),
            tree,
        })
    }

    #[test]
    fn panel_depth_is_checked_before_anything_recursive() {
        assert!(check(&panel(chain(16)), owns).is_ok());
        assert!(refused(&panel(chain(17))));
        // Far deeper than the stack could take; must not recurse (no Debug,
        // Clone or PartialEq on it, either).
        assert!(refused(&panel(chain(200_000))));
        assert!(refused(&req(Request::UpdateNode {
            panel: "main".into(),
            node: chain(200_000)
        })));
    }

    #[test]
    fn panel_size_and_node_count_are_bounded() {
        let wide = UiNode::new(
            "root",
            UiKind::Column,
            (0..2000)
                .map(|i| UiNode::new(format!("n{i}"), UiKind::Divider, vec![]))
                .collect(),
        );
        // 1 + 2000 nodes.
        assert!(refused(&panel(wide)));
        let ok = UiNode::new(
            "root",
            UiKind::Column,
            (0..1999)
                .map(|i| UiNode::new(format!("n{i}"), UiKind::Divider, vec![]))
                .collect(),
        );
        assert!(check(&panel(ok), owns).is_ok());
        let fat = UiNode::new(
            "t",
            UiKind::Text {
                text: "x".repeat(MAX_PANEL_BYTES + 1),
                style: TextStyle::Body,
            },
            vec![],
        );
        // Over 256 KiB is not a bad message: the panel store refuses it with
        // an error and a strike (`panels.rs`), and the host lives on.
        assert!(check(&panel(fat), owns).is_ok());
    }

    #[test]
    fn panel_numbers_must_be_finite() {
        let node = |kind| panel(UiNode::new("v", kind, vec![]));
        assert!(data_refused(&node(UiKind::Value {
            label: "x".into(),
            number: f64::NAN,
            quantity: Quantity::Count
        })));
        assert!(data_refused(&node(UiKind::Number {
            label: "x".into(),
            value: 1.0,
            min: 0.0,
            max: f64::INFINITY,
            step: 1.0,
            quantity: Quantity::Count,
            slider: false
        })));
        assert!(data_refused(&node(UiKind::Chart {
            kind: ChartKind::Line,
            x: Axis::Time,
            series: vec![Series {
                name: "s".into(),
                points: vec![(0.0, f64::NAN)]
            }]
        })));
        assert!(data_refused(&node(UiKind::Progress {
            job: None,
            fraction: Some(f32::NAN),
            text: String::new()
        })));
        assert!(data_refused(&node(UiKind::Progress {
            job: None,
            fraction: Some(1.5),
            text: String::new()
        })));
    }

    #[test]
    fn the_new_widgets_are_checked_like_the_old_ones() {
        let node = |kind| panel(UiNode::new("v", kind, vec![]));
        let row = |c: Cell| UiKind::DataTable {
            columns: vec!["a".into()],
            rows: vec![vec![c]],
        };
        // A table of good cells passes; a cell with NaN or off the globe
        // does not.
        for good in [
            Cell::Number(1.5, Quantity::SpeedMps),
            Cell::Time(5),
            Cell::Position(ll(10.0, -179.0)),
            Cell::Text("x".into()),
        ] {
            assert!(!data_refused(&node(row(good))));
        }
        // A time is not the engine's to refuse: the host does, and the app
        // shows "—" for one it cannot show.
        assert!(!refused(&node(row(Cell::Time(i64::MAX)))));
        assert!(!data_refused(&node(row(Cell::Time(i64::MAX)))));
        assert!(data_refused(&node(row(Cell::Number(
            f64::NAN,
            Quantity::Count
        )))));
        assert!(data_refused(&node(row(Cell::Position(ll(91.0, 0.0))))));
        assert!(data_refused(&node(row(Cell::Position(ll(
            0.0,
            f64::INFINITY
        ))))));
        // Too many rows or columns, for a tree built another way.
        assert!(refused(&node(UiKind::DataTable {
            columns: vec![],
            rows: vec![vec![]; MAX_TABLE_ROWS + 1],
        })));
        assert!(refused(&node(UiKind::DataTable {
            columns: vec![String::new(); MAX_TABLE_COLUMNS + 1],
            rows: vec![],
        })));
        assert!(data_refused(&node(UiKind::DataChart {
            kind: ChartKind::Line,
            x: Axis::Time,
            y: Quantity::HeightM,
            series: vec![Series {
                name: "s".into(),
                points: vec![(f64::NAN, 0.0)]
            }]
        })));
        // A box: any west and east on the globe, even west above east (it
        // crosses 180 degrees); south above north, NaN or off the globe, no.
        let area = |s, w, n, e| {
            node(UiKind::Area {
                label: "a".into(),
                at: Some(GeoBox {
                    south_deg: s,
                    west_deg: w,
                    north_deg: n,
                    east_deg: e,
                }),
            })
        };
        assert!(!data_refused(&area(-1.0, 10.0, 1.0, 20.0)));
        assert!(!data_refused(&area(-1.0, 179.0, 1.0, -179.0)));
        assert!(data_refused(&area(2.0, 0.0, 1.0, 1.0)));
        assert!(data_refused(&area(0.0, 0.0, 91.0, 1.0)));
        assert!(data_refused(&area(0.0, -181.0, 1.0, 1.0)));
        assert!(data_refused(&area(f64::NAN, 0.0, 1.0, 1.0)));
        assert!(!data_refused(&node(UiKind::Area {
            label: "a".into(),
            at: None
        })));
    }

    #[test]
    fn reads_have_finite_positions_and_proposals_are_left_to_drafts() {
        let route = |p| {
            req(Request::Propose(DraftProposal {
                data: ProposedData::NewRoute(RouteData {
                    name: "r".into(),
                    points: p,
                }),
                note: None,
            }))
        };
        assert!(check(&route(vec![ll(1.0, 1.0)]), owns).is_ok());
        // A bad proposal is the plugin's to be told (an error answer from
        // `drafts::build`), not a reason to kill the host.
        assert!(check(&route(vec![ll(f64::NAN, 1.0)]), owns).is_ok());
        // Bad values in a read or a progress report refuse that one message
        // (`request_data`); they do not stop the host.
        let progress = |f| {
            req(Request::Progress {
                job: 1,
                fraction: Some(f),
                text: String::new(),
            })
        };
        assert!(!refused(&req(Request::ReadVariation(ll(0.0, f64::NAN)))));
        assert!(data_refused(&req(Request::ReadVariation(ll(
            0.0,
            f64::NAN
        )))));
        assert!(data_refused(&req(Request::ReadVariation(ll(91.0, 0.0)))));
        assert!(!data_refused(&req(Request::ReadVariation(ll(
            -90.0, 180.0
        )))));
        let marks = |s, w, n, e| {
            req(Request::ReadMarksInBox {
                south_deg: s,
                west_deg: w,
                north_deg: n,
                east_deg: e,
                max: 10,
            })
        };
        assert!(
            data_refused(&marks(2.0, 0.0, 1.0, 1.0)),
            "south above north"
        );
        assert!(!refused(&marks(f64::NAN, 0.0, 1.0, 1.0)));
        assert!(data_refused(&marks(f64::NAN, 0.0, 1.0, 1.0)));
        assert!(data_refused(&marks(0.0, 0.0, 1.0, 181.0)));
        assert!(!data_refused(&marks(-1.0, 179.0, 1.0, -179.0)));
        assert!(!refused(&progress(f32::NAN)));
        assert!(data_refused(&progress(f32::NAN)));
        assert!(data_refused(&progress(1.5)));
        assert!(!data_refused(&progress(0.5)));
    }

    #[test]
    fn long_urls_are_refused() {
        let f = |url: String| {
            req(Request::Fetch(FetchRequest {
                method: HttpMethod::Get,
                url,
                headers: vec![],
                body: vec![],
                to_file: None,
            }))
        };
        assert!(check(&f("https://example.org/".into()), owns).is_ok());
        assert!(!data_refused(&f("https://example.org/".into())));
        let long = f(format!("https://example.org/{}", "a".repeat(3000)));
        assert!(!refused(&long), "one message, not the host");
        assert!(data_refused(&long));
        let hdr = |k: usize, v: usize| {
            req(Request::Fetch(FetchRequest {
                method: HttpMethod::Get,
                url: "https://e.org/".into(),
                headers: vec![("k".repeat(k), "v".repeat(v))],
                body: vec![],
                to_file: None,
            }))
        };
        assert!(!data_refused(&hdr(256, 4096)));
        assert!(data_refused(&hdr(257, 1)));
        assert!(data_refused(&hdr(1, 4097)));
        let file = |n: usize| {
            req(Request::Fetch(FetchRequest {
                method: HttpMethod::Get,
                url: "https://e.org/".into(),
                headers: vec![],
                body: vec![],
                to_file: Some("f".repeat(n)),
            }))
        };
        assert!(!data_refused(&file(255)));
        assert!(data_refused(&file(256)));
        let pick = |t: usize, e: usize| {
            req(Request::PickFile {
                title: "t".repeat(t),
                extensions: vec!["e".repeat(e)],
            })
        };
        assert!(!data_refused(&pick(200, 16)));
        assert!(data_refused(&pick(201, 1)));
        assert!(data_refused(&pick(1, 17)));
        assert!(!refused(&pick(201, 17)));
    }

    #[test]
    fn clip_cuts_on_chars_and_cleans_control_characters() {
        assert_eq!(clip("hello", 10), "hello");
        assert_eq!(clip("héllo wörld", 5), "héllo");
        assert_eq!(clip("a\u{0}b\u{7}c\nd", 10), "a b c\nd");
        assert_eq!(clip(&"x".repeat(5000), MAX_NOTE_CHARS).chars().count(), 300);
        assert_eq!(clip("", 5), "");
    }
}
