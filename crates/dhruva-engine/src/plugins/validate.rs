// SPDX-License-Identifier: GPL-3.0-or-later

//! Meaning-level checks on what the host sends (spec §6.7).
//!
//! Decoding (`dhruva-plugin-protocol`) already bounds sizes: wire size,
//! collection counts, panel node count and depth. These checks are about
//! meaning: who a message is from, finite numbers, ranges, strings that have
//! no wire limit. A failed check means the host sent a bad message: it is
//! killed and the plugin the message names gets a strike.
//!
//! Nothing here recurses on a panel tree, and the depth is checked before
//! the tree is walked, sized or formatted (`UiNode`'s derived `Clone`,
//! `Debug` and `PartialEq` recurse).

use dhruva_plugin_protocol::{
    DraftProposal, FromHost, Geometry, LatLon, MAX_FEATURE_POINTS, MAX_PANEL_DEPTH,
    MAX_PANEL_NODES, Offers, PluginId, ProposedData, Request, UiKind, UiNode, tree_depth,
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
pub const MAX_URL_BYTES: usize = 2048;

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
        FromHost::Loaded { plugin, offers, .. } => {
            owner(plugin)?;
            check_offers(offers)
        }
        FromHost::LoadFailed { plugin, .. } | FromHost::Fault { plugin, .. } => owner(plugin),
        FromHost::Request {
            plugin, request, ..
        } => {
            owner(plugin)?;
            check_request(request)
        }
    }
}

fn id(s: &str, what: &str) -> R {
    if s.is_empty() || s.len() > MAX_ID_BYTES {
        return bad(format!(
            "{what}: id is empty or longer than {MAX_ID_BYTES} bytes"
        ));
    }
    if s.chars().any(char::is_control) {
        return bad(format!("{what}: id has a control character"));
    }
    Ok(())
}

fn short_id(s: &str, what: &str) -> R {
    if s.len() > MAX_ID_BYTES {
        return bad(format!("{what} is too long"));
    }
    Ok(())
}

fn label(s: &str, what: &str) -> R {
    if s.chars().count() > MAX_LABEL_CHARS {
        return bad(format!("{what} is longer than {MAX_LABEL_CHARS} chars"));
    }
    Ok(())
}

fn opt_label(s: &Option<String>, what: &str) -> R {
    s.as_deref().map_or(Ok(()), |s| label(s, what))
}

fn finite(x: f64, what: &str) -> R {
    if x.is_finite() {
        Ok(())
    } else {
        bad(format!("{what} is not a finite number"))
    }
}

fn finite32(x: f32, what: &str) -> R {
    if x.is_finite() {
        Ok(())
    } else {
        bad(format!("{what} is not a finite number"))
    }
}

fn pos(p: &LatLon, what: &str) -> R {
    finite(p.lat_deg, what)?;
    finite(p.lon_deg, what)?;
    if p.lat_deg.abs() > 90.0 || p.lon_deg.abs() > 180.0 {
        return bad(format!("{what} is off the globe"));
    }
    Ok(())
}

fn check_offers(o: &Offers) -> R {
    for l in &o.layers {
        id(&l.id, "layer")?;
        label(&l.name, "layer name")?;
    }
    for p in &o.panels {
        id(&p.id, "panel")?;
        label(&p.title, "panel title")?;
    }
    for c in &o.commands {
        id(&c.name, "command")?;
        label(&c.title, "command title")?;
    }
    Ok(())
}

fn check_request(r: &Request) -> R {
    match r {
        Request::Log(_) | Request::ReadFix | Request::ReadRoutes | Request::Notice(_) => Ok(()),
        Request::SetLayer(d) => {
            id(&d.layer, "layer")?;
            if d.features.len() > dhruva_plugin_protocol::MAX_FEATURES {
                return bad("too many features");
            }
            for f in &d.features {
                opt_label(&f.id, "feature id")?;
                if let Some(t) = &f.details
                    && t.chars().count() > MAX_DETAILS_CHARS
                {
                    return bad("feature details are too long");
                }
                check_geometry(&f.geometry)?;
            }
            Ok(())
        }
        Request::RemoveLayer(l) => id(l, "layer"),
        Request::SetPanel { panel, tree } => {
            id(panel, "panel")?;
            check_tree(tree)
        }
        Request::UpdateNode { panel, node } => {
            id(panel, "panel")?;
            check_tree(node)
        }
        Request::Propose(d) => check_proposal(d),
        Request::ReadRoute(s) | Request::ReadMark(s) => short_id(s, "id"),
        Request::ReadMarksInBox {
            south_deg,
            west_deg,
            north_deg,
            east_deg,
            ..
        } => {
            for (v, w) in [(south_deg, "south"), (north_deg, "north")] {
                finite(*v, w)?;
                if v.abs() > 90.0 {
                    return bad(format!("{w} is off the globe"));
                }
            }
            for (v, w) in [(west_deg, "west"), (east_deg, "east")] {
                finite(*v, w)?;
                if v.abs() > 180.0 {
                    return bad(format!("{w} is off the globe"));
                }
            }
            Ok(())
        }
        Request::ReadTracks { .. } | Request::ReadActive { .. } => Ok(()),
        Request::ReadTrack { id: t, .. } => short_id(t, "track id"),
        Request::ReadVariation(p) => pos(p, "position"),
        Request::Fetch(f) => {
            if f.url.len() > MAX_URL_BYTES {
                return bad("url is too long");
            }
            for (k, v) in &f.headers {
                if k.len() > 256 || v.len() > 4096 {
                    return bad("header is too long");
                }
            }
            if let Some(n) = &f.to_file
                && n.len() > 255
            {
                return bad("file name is too long");
            }
            Ok(())
        }
        Request::PickFile { title, extensions } => {
            label(title, "picker title")?;
            for e in extensions {
                if e.len() > 16 {
                    return bad("extension is too long");
                }
            }
            Ok(())
        }
        Request::Progress { fraction, .. } => match fraction {
            Some(f) => {
                finite32(*f, "progress")?;
                if !(0.0..=1.0).contains(f) {
                    return bad("progress is outside 0 to 1");
                }
                Ok(())
            }
            None => Ok(()),
        },
    }
}

fn check_geometry(g: &Geometry) -> R {
    match g {
        Geometry::Point {
            at,
            rotation_deg,
            label: l,
            ..
        } => {
            pos(at, "point")?;
            finite32(*rotation_deg, "rotation")?;
            opt_label(l, "label")
        }
        Geometry::Polyline {
            points,
            width_mm,
            label: l,
            ..
        } => {
            finite32(*width_mm, "line width")?;
            opt_label(l, "label")?;
            check_points(points)
        }
        Geometry::Polygon {
            points, width_mm, ..
        } => {
            finite32(*width_mm, "line width")?;
            check_points(points)
        }
        Geometry::Text { at, text } => {
            pos(at, "text")?;
            label(text, "text")
        }
    }
}

fn check_points(points: &[LatLon]) -> R {
    if points.len() > MAX_FEATURE_POINTS {
        return bad("too many points in a feature");
    }
    points.iter().try_for_each(|p| pos(p, "point"))
}

fn check_proposal(d: &DraftProposal) -> R {
    // The note is cut to `MAX_NOTE_CHARS` when it is kept, not refused.
    match &d.data {
        ProposedData::NewRoute(r) => {
            label(&r.name, "route name")?;
            check_points(&r.points)
        }
        ProposedData::NewMarks(m) => m.iter().try_for_each(|m| {
            label(&m.name, "mark name")?;
            pos(&m.at, "mark")
        }),
        ProposedData::NewTrack(t) => {
            label(&t.name, "track name")?;
            t.points.iter().try_for_each(|(_, p)| pos(p, "track point"))
        }
    }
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
        id(&n.id, "node")?;
        check_kind(&n.kind)?;
        todo.extend(n.children.iter());
    }
    // The 256 KiB limit is not checked here: a panel over it is the plugin's
    // doing (the host does not stop it), so `panels.rs` refuses it with a
    // strike instead of killing the host for everyone.
    Ok(())
}

fn check_kind(k: &UiKind) -> R {
    match k {
        UiKind::Value { number, .. } => finite(*number, "value"),
        UiKind::Number {
            value,
            min,
            max,
            step,
            ..
        } => {
            for (v, w) in [(value, "value"), (min, "min"), (max, "max"), (step, "step")] {
                finite(*v, w)?;
            }
            Ok(())
        }
        UiKind::Chart { series, .. } => {
            for s in series {
                for (x, y) in &s.points {
                    finite(*x, "chart x")?;
                    finite(*y, "chart y")?;
                }
            }
            Ok(())
        }
        UiKind::Progress {
            fraction: Some(f), ..
        } => {
            finite32(*f, "progress")?;
            if !(0.0..=1.0).contains(f) {
                return bad("progress is outside 0 to 1");
            }
            Ok(())
        }
        UiKind::Position { at: Some(p), .. } => pos(p, "position"),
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
    fn layers_with_bad_numbers_are_refused() {
        for bad in [f64::NAN, f64::INFINITY, 91.0, -91.0] {
            assert!(refused(&req(layer(line(vec![ll(bad, 0.0)])))), "{bad}");
        }
        for bad in [f64::NAN, f64::NEG_INFINITY, 181.0] {
            assert!(refused(&req(layer(line(vec![ll(0.0, bad)])))), "{bad}");
        }
        assert!(refused(&req(layer(Geometry::Point {
            at: ll(f64::NAN, 0.0),
            symbol: Symbol::Plugin(PluginSymbol::Dot),
            rotation_deg: 0.0,
            label: None
        }))));
        assert!(refused(&req(layer(Geometry::Point {
            at: ll(0.0, 0.0),
            symbol: Symbol::Plugin(PluginSymbol::Dot),
            rotation_deg: f32::NAN,
            label: None
        }))));
        assert!(refused(&req(layer(Geometry::Text {
            at: ll(0.0, f64::INFINITY),
            text: "x".into()
        }))));
        assert!(refused(&req(layer(Geometry::Polygon {
            points: vec![ll(0.0, 0.0), ll(1.0, f64::NAN)],
            width_mm: 0.3,
            style: LineStyle::Solid,
            fill_alpha: 10
        }))));
        assert!(refused(&req(layer(Geometry::Polyline {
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
                layer: id.into(),
                features: vec![],
            }))
        };
        assert!(check(&bad_layer("ring"), owns).is_ok());
        assert!(refused(&bad_layer("")));
        assert!(refused(&bad_layer(&"x".repeat(MAX_ID_BYTES + 1))));
        assert!(refused(&bad_layer("a\u{0}b")));
        assert!(refused(&req(Request::RemoveLayer("x".repeat(129)))));
        let long_label = req(layer(Geometry::Polyline {
            points: vec![ll(0.0, 0.0)],
            width_mm: 0.3,
            style: LineStyle::Solid,
            label: Some("x".repeat(MAX_LABEL_CHARS + 1)),
        }));
        assert!(refused(&long_label));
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
        assert!(refused(&node(UiKind::Value {
            label: "x".into(),
            number: f64::NAN,
            quantity: Quantity::Count
        })));
        assert!(refused(&node(UiKind::Number {
            label: "x".into(),
            value: 1.0,
            min: 0.0,
            max: f64::INFINITY,
            step: 1.0,
            quantity: Quantity::Count,
            slider: false
        })));
        assert!(refused(&node(UiKind::Chart {
            kind: ChartKind::Line,
            x: Axis::Time,
            series: vec![Series {
                name: "s".into(),
                points: vec![(0.0, f64::NAN)]
            }]
        })));
        assert!(refused(&node(UiKind::Progress {
            job: None,
            fraction: Some(f32::NAN),
            text: String::new()
        })));
        assert!(refused(&node(UiKind::Progress {
            job: None,
            fraction: Some(1.5),
            text: String::new()
        })));
    }

    #[test]
    fn proposed_routes_and_reads_have_finite_positions() {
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
        assert!(refused(&route(vec![ll(f64::NAN, 1.0)])));
        assert!(refused(&req(Request::ReadVariation(ll(0.0, f64::NAN)))));
        assert!(refused(&req(Request::ReadMarksInBox {
            south_deg: f64::NAN,
            west_deg: 0.0,
            north_deg: 1.0,
            east_deg: 1.0,
            max: 10
        })));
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
        assert!(refused(&f(format!(
            "https://example.org/{}",
            "a".repeat(3000)
        ))));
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
