// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Limits applied in the host, before anything goes on the wire.
//!
//! The engine decodes what the host sends with bounded decoders and kills a
//! host that sends something over a limit. A plugin must never be able to
//! cause that, so every limit the decoders enforce is checked here first and
//! the plugin gets `invalid-input` or `too-large` instead.

use crate::linker::bindings::dhruva::plugin::{fields as wf, types as w};
use dhruva_plugin_protocol::{self as p, HostError};

/// Largest panel tree on the wire (spec §6.6).
pub const MAX_PANEL_BYTES: usize = 256 * 1024;
/// Largest encoded message to the engine (a request, a result, a `Loaded`
/// with its compiled bytes): the one limit the engine's reader accepts.
pub const MAX_REQUEST_BYTES: usize = p::MAX_HOST_MSG_BODY;

/// Says when a refusal of a plugin's data may go in the log: once in ten
/// seconds, so a plugin that sends bad data every refresh cannot fill it.
#[derive(Default)]
pub struct RefusalLog {
    last: std::sync::Mutex<Option<std::time::Duration>>,
}

impl RefusalLog {
    /// How long a logged refusal silences the next ones.
    pub const GAP: std::time::Duration = std::time::Duration::from_secs(10);

    /// True (and remembered) if a line may be logged at host time `now`.
    pub fn due(&self, now: std::time::Duration) -> bool {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| now < t + Self::GAP) {
            return false;
        }
        *last = Some(now);
        true
    }
}

fn too_large() -> HostError {
    HostError::TooLarge
}

/// Count limits of a layer, checked on the plugin's own data before it is
/// converted (a layer can be 200,000 features).
pub fn check_layer(l: &w::LayerData) -> Result<(), HostError> {
    if l.features.len() > p::MAX_FEATURES {
        return Err(too_large());
    }
    for f in &l.features {
        let n = match &f.geometry {
            w::Geometry::Polyline(g) => g.points.len(),
            w::Geometry::Polygon(g) => g.points.len(),
            w::Geometry::Point(_) | w::Geometry::Text(_) => 0,
        };
        if n > p::MAX_FEATURE_POINTS {
            return Err(too_large());
        }
    }
    Ok(())
}

/// The requests that carry one layer: a single `SetLayer` if it fits in one
/// message, else `LayerPart`s in order and a `LayerCommit`. Refused as
/// `too-large` if the layer is over 32 MiB encoded, or one feature is too
/// big for a part. A time-based layer (one range for each feature) is cut
/// the same way, each range travelling with its feature and counted in the
/// sizes; a layer whose ranges do not match its features is refused as
/// `invalid-input`. Nothing is sent here; the caller sends them in order.
pub fn layer_requests(data: p::LayerData) -> Result<Vec<p::Request>, HostError> {
    // Room in each part for the envelope (plugin id, request id, layer id,
    // counts).
    const HEADROOM: usize = 1024;
    let p::LayerData {
        layer,
        features,
        times,
    } = data;
    p::check_layer_times(features.len(), times.len()).map_err(HostError::InvalidInput)?;
    let wire = |f: &p::Feature| postcard::experimental::serialized_size(f).map_err(|_| too_large());
    let time_wire = |t: &p::TimeRange| {
        postcard::experimental::serialized_size(t)
            .map(|n| (n, n + std::mem::size_of::<p::TimeRange>()))
            .map_err(|_| too_large())
    };
    // The features of the part being filled, and their ranges.
    type Part = (Vec<p::Feature>, Vec<p::TimeRange>);
    let mut parts: Vec<Part> = Vec::new();
    let mut cur: Part = (Vec::new(), Vec::new());
    let (mut cur_wire, mut cur_cost, mut total) = (0usize, 0usize, 0usize);
    let mut times = times.into_iter();
    for f in features {
        let t = times.next();
        let mut w = wire(&f)?;
        let mut c = p::feature_cost(&f, w);
        if let Some(t) = &t {
            let (tw, tc) = time_wire(t)?;
            w += tw;
            c += tc;
        }
        if w > p::MAX_LAYER_PART_WIRE - HEADROOM || c > p::MAX_LAYER_PART_COST - HEADROOM {
            return Err(too_large());
        }
        total = total.saturating_add(w);
        if total > p::MAX_LAYER_BYTES {
            return Err(too_large());
        }
        if cur_wire + w > p::MAX_LAYER_PART_WIRE - HEADROOM
            || cur_cost + c > p::MAX_LAYER_PART_COST - HEADROOM
        {
            parts.push(std::mem::take(&mut cur));
            cur_wire = 0;
            cur_cost = 0;
        }
        cur_wire += w;
        cur_cost += c;
        cur.0.push(f);
        cur.1.extend(t);
    }
    if parts.is_empty() {
        return Ok(vec![p::Request::SetLayer(p::LayerData {
            layer,
            features: cur.0,
            times: cur.1,
        })]);
    }
    parts.push(cur);
    let n = u32::try_from(parts.len()).map_err(|_| too_large())?;
    let mut out: Vec<p::Request> = parts
        .into_iter()
        .zip(0u32..)
        .map(|((features, times), seq)| {
            p::Request::LayerPart(p::LayerPart {
                layer: layer.clone(),
                seq,
                features,
                times,
            })
        })
        .collect();
    out.push(p::Request::LayerCommit { layer, parts: n });
    Ok(out)
}

/// The requests that carry one field (`publish`, or `replace` of
/// `replaces`): the rules of the WIT are all checked here, on the plugin's own
/// data, before part 0 goes, so a refusal sends nothing and a field over a
/// limit never reaches the engine's decoder. Then [`FieldUpload`] gives
/// `FieldPart`s in order and a `FieldCommit`, each made when asked for (the
/// plugin's field is not copied whole).
pub fn field_upload<'a>(
    upload: u32,
    replaces: Option<String>,
    meta: p::FieldMeta,
    data: &'a [wf::Grid],
) -> Result<FieldUpload<'a>, HostError> {
    let invalid = |t: &str| HostError::InvalidInput(t.into());
    let Some(first) = data.first() else {
        return Err(invalid("a field needs at least one grid"));
    };
    if data.len() > p::MAX_FIELD_STEPS {
        return Err(too_large());
    }
    if data.len() != meta.valid_times_ms.len() {
        return Err(invalid("one grid for each valid time"));
    }
    let comps = meta.quantity.components() as u64;
    for g in data {
        let area: p::Bbox = g.area.into();
        p::check_bbox(&area, "a grid area")?;
        if g.columns < 2 || g.rows < 2 {
            return Err(invalid("a grid needs at least 2 columns and 2 rows"));
        }
        let n = u64::from(g.columns) * u64::from(g.rows);
        if n > p::MAX_FIELD_POINTS {
            return Err(too_large());
        }
        if g.values.len() as u64 != n * comps {
            return Err(invalid("values do not match columns and rows"));
        }
        let same = g.columns == first.columns
            && g.rows == first.rows
            && p::Bbox::from(g.area) == p::Bbox::from(first.area);
        if !same {
            return Err(invalid(
                "all grids of a field have the same area, columns and rows",
            ));
        }
    }
    let head = p::FieldHead {
        replaces,
        meta,
        area: first.area.into(),
        columns: first.columns,
        rows: first.rows,
    };
    p::check_field_head(&head, p::MAX_FIELD_PLUGIN_BYTES)?;
    let total_bytes = head
        .total_values()
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(too_large)?;
    let parts = total_bytes.div_ceil(p::MAX_FIELD_PART_BYTES as u64).max(1) as u32;
    Ok(FieldUpload {
        upload,
        head: Some(head),
        data,
        grid: 0,
        at: 0,
        seq: 0,
        parts,
    })
}

/// The requests of one field, made one at a time (see [`field_upload`]).
pub struct FieldUpload<'a> {
    upload: u32,
    head: Option<p::FieldHead>,
    data: &'a [wf::Grid],
    grid: usize,
    at: usize,
    seq: u32,
    parts: u32,
}

impl Iterator for FieldUpload<'_> {
    type Item = p::Request;

    fn next(&mut self) -> Option<p::Request> {
        if self.seq > self.parts {
            return None;
        }
        if self.seq == self.parts {
            self.seq += 1;
            return Some(p::Request::FieldCommit {
                upload: self.upload,
                parts: self.parts,
            });
        }
        // Up to one part of values, across grids.
        let mut want = p::MAX_FIELD_PART_BYTES / 4;
        let mut bytes = Vec::new();
        while want > 0 && self.grid < self.data.len() {
            let g = &self.data[self.grid].values;
            let take = want.min(g.len() - self.at);
            for x in &g[self.at..self.at + take] {
                bytes.extend_from_slice(&x.to_le_bytes());
            }
            self.at += take;
            want -= take;
            if self.at == g.len() {
                self.grid += 1;
                self.at = 0;
            }
        }
        let part = p::FieldPart {
            upload: self.upload,
            seq: self.seq,
            head: self.head.take(),
            values_le: bytes,
        };
        self.seq += 1;
        Some(p::Request::FieldPart(part))
    }
}

/// Turn the flat pre-order list a plugin gives into a tree, refusing one that
/// is over the node or depth limit or that is not one complete tree. Never
/// recurses.
pub fn flat_to_tree(flat: Vec<w::UiFlatNode>) -> Result<p::UiNode, HostError> {
    if flat.len() > p::MAX_PANEL_NODES {
        return Err(too_large());
    }
    // Each entry is a parent still waiting for children.
    let mut stack: Vec<(p::UiNode, u32)> = Vec::new();
    let mut root: Option<p::UiNode> = None;
    for n in flat {
        if root.is_some() {
            return Err(HostError::InvalidInput(
                "more nodes after the tree is complete".into(),
            ));
        }
        p::check_id(&n.id, "node").map_err(HostError::InvalidInput)?;
        let mut kind: p::UiKind = n.kind.into();
        check_kind(&kind)?;
        p::clamp_progress(&mut kind).map_err(HostError::InvalidInput)?;
        check_data(&kind)?;
        check_extras(&kind, n.off.as_deref(), &n.hints)?;
        let mut node = p::UiNode::new(n.id, kind, Vec::new());
        node.off = n.off;
        node.hints = n.hints;
        stack.push((node, n.child_count));
        if stack.len() > p::MAX_PANEL_DEPTH {
            return Err(too_large());
        }
        while matches!(stack.last(), Some((_, 0))) {
            let Some((node, _)) = stack.pop() else { break };
            match stack.last_mut() {
                Some((parent, left)) => {
                    parent.children.push(node);
                    *left -= 1;
                }
                None => root = Some(node),
            }
        }
    }
    root.ok_or_else(|| HostError::InvalidInput("the tree is empty or not complete".into()))
}

/// Bad data in one widget: a number that is not finite, a position off the
/// globe, a bad box, a time outside 1970 to 9999. Such a message never goes
/// to the engine (which would refuse it too): the plugin is told
/// `invalid-input` and nothing else happens (no strike).
fn check_data(k: &p::UiKind) -> Result<(), HostError> {
    p::kind_numbers(k)
        .and_then(|()| p::kind_times(k))
        .map_err(HostError::InvalidInput)
}

/// The lengths of a node's reason, hints and place name.
fn check_extras(
    kind: &p::UiKind,
    off: Option<&str>,
    hints: &[(String, String)],
) -> Result<(), HostError> {
    let long = |s: &str, max: usize| s.chars().count() > max;
    let why = if off.is_some_and(|o| long(o, p::MAX_OFF_CHARS)) {
        format!("off: at most {} characters", p::MAX_OFF_CHARS)
    } else if hints.len() > p::MAX_HINTS {
        format!("at most {} hints on a node", p::MAX_HINTS)
    } else if hints
        .iter()
        .any(|(n, v)| n.len() > p::MAX_HINT_NAME_BYTES || v.len() > p::MAX_HINT_VALUE_BYTES)
    {
        format!(
            "a hint: at most {} bytes of name and {} of value",
            p::MAX_HINT_NAME_BYTES,
            p::MAX_HINT_VALUE_BYTES
        )
    } else if matches!(kind, p::UiKind::Position { name: Some(n), .. } if long(n, p::MAX_LABEL_CHARS))
    {
        format!("position name: at most {} characters", p::MAX_LABEL_CHARS)
    } else {
        return Ok(());
    };
    Err(HostError::InvalidInput(why))
}

/// Whether the lists inside one cell are within their limits.
fn cell_fits(c: &p::Cell) -> bool {
    !matches!(c, p::Cell::FieldHere(ids) if ids.len() > p::MAX_FIELD_HERE_IDS)
}

/// The collection limits of one widget.
fn check_kind(k: &p::UiKind) -> Result<(), HostError> {
    let ok = match k {
        p::UiKind::Facts { rows } => rows.len() <= p::MAX_FACTS_ROWS,
        p::UiKind::Table { columns, rows } => {
            columns.len() <= p::MAX_TABLE_COLUMNS
                && rows.len() <= p::MAX_TABLE_ROWS
                && rows.iter().all(|r| r.len() <= p::MAX_TABLE_COLUMNS)
        }
        p::UiKind::Chart { series, .. } => {
            series.len() <= p::MAX_SERIES
                && series
                    .iter()
                    .all(|s| s.points.len() <= p::MAX_SERIES_POINTS)
        }
        p::UiKind::DataTable { columns, rows } => {
            columns.len() <= p::MAX_TABLE_COLUMNS
                && rows.len() <= p::MAX_TABLE_ROWS
                && rows.iter().all(|r| r.len() <= p::MAX_TABLE_COLUMNS)
                && rows.iter().flatten().all(cell_fits)
        }
        p::UiKind::Rows { rows, .. } => {
            rows.len() <= p::MAX_UI_ROWS
                && rows.iter().all(|r| {
                    r.detail.len() <= p::MAX_ROW_CELLS
                        && r.detail.iter().chain(&r.value).all(cell_fits)
                })
        }
        p::UiKind::DataChart { series, .. } => {
            series.len() <= p::MAX_SERIES
                && series
                    .iter()
                    .all(|s| s.points.len() <= p::MAX_SERIES_POINTS)
        }
        p::UiKind::Choice { options, .. } => options.len() <= p::MAX_CHOICE_OPTIONS,
        p::UiKind::TextField { value, .. } => value.chars().count() <= p::MAX_TEXT_FIELD_CHARS,
        _ => true,
    };
    if ok { Ok(()) } else { Err(too_large()) }
}

/// The limits of a storage call that the wire would not take, and the name
/// length. What a name may hold is the engine's rule, answered there.
fn check_storage(op: &mut p::StorageOp) -> Result<(), HostError> {
    use p::StorageOp as S;
    let long = |n: &str| {
        if n.len() > p::MAX_FILE_NAME_BYTES {
            Err(HostError::InvalidInput("the file name is too long".into()))
        } else {
            Ok(())
        }
    };
    match op {
        S::Read { name, len, .. } => {
            long(name)?;
            *len = (*len).min(p::MAX_FILE_PART_BYTES as u32);
        }
        S::Write { name, data, .. } => {
            long(name)?;
            if data.len() > p::MAX_FILE_PART_BYTES {
                return Err(HostError::InvalidInput(format!(
                    "a write is at most {} bytes: write in parts",
                    p::MAX_FILE_PART_BYTES
                )));
            }
        }
        S::SetSize { name, .. } | S::Size { name } | S::Remove { name } => long(name)?,
        S::Rename { from, to } => {
            long(from)?;
            long(to)?;
        }
        S::List => {}
    }
    Ok(())
}

/// Limits of a request that is ready to send: clamps what is clamped,
/// refuses what is refused, and keeps the encoded size under the frame cap
/// (a panel under 256 KiB).
pub fn check_request(req: &mut p::Request) -> Result<(), HostError> {
    match req {
        // `chart-query`: the numbers and the sizes, before anything is sent
        // (the engine checks them again).
        p::Request::ChartCheck { segments, options } => {
            p::check_chart_options(options)?;
            if segments.len() > p::MAX_CHECK_SEGMENTS {
                return Err(too_large());
            }
            for (i, s) in segments.iter().enumerate() {
                p::check_chart_position(&s.from, &format!("segment {i} from"))?;
                p::check_chart_position(&s.to, &format!("segment {i} to"))?;
            }
        }
        p::Request::ChartMask {
            area,
            cell_deg,
            options,
        } => {
            p::check_mask_request(area, *cell_deg, options)?;
        }
        p::Request::ReadMarksInBox {
            south_deg,
            west_deg,
            north_deg,
            east_deg,
            max,
        } => {
            p::check_corners(*south_deg, *west_deg, *north_deg, *east_deg, "box")
                .map_err(HostError::InvalidInput)?;
            *max = (*max).min(p::MAX_MARKS_IN_BOX as u16);
        }
        p::Request::ReadTracks { page_size, .. } => {
            if usize::from(*page_size) > p::MAX_TRACKS_PAGE {
                return Err(HostError::InvalidInput(format!(
                    "page-size is at most {}",
                    p::MAX_TRACKS_PAGE
                )));
            }
        }
        // Bad values never go to the engine (which would refuse them too):
        // the plugin that sends one is told `invalid-input` here.
        p::Request::ReadVariation(at) => {
            p::check_position(at, "position").map_err(HostError::InvalidInput)?;
        }
        p::Request::Progress {
            fraction: Some(f), ..
        } => {
            *f = p::check_progress(*f).map_err(HostError::InvalidInput)?;
        }
        p::Request::ReadTrack { id, max_points, .. } => {
            p::check_short_id(id, "track id").map_err(HostError::InvalidInput)?;
            *max_points = (*max_points).min(p::MAX_READ_POINTS as u32);
        }
        p::Request::ReadActive { max_points } => {
            *max_points = (*max_points).min(p::MAX_READ_POINTS as u32);
        }
        // A read is cut to one part (the plugin reads on); a write over one
        // part is the plugin's mistake, told here, nothing sent. A name over
        // the rule is refused here too (the engine checks the rest).
        p::Request::Storage(op) => check_storage(op)?,
        p::Request::PickedRead { len, .. } => {
            *len = (*len).min(p::MAX_FILE_PART_BYTES as u32);
        }
        // More than the wire holds is the plugin's mistake, told here. The
        // engine checks the name and the arguments against the command.
        p::Request::StartJob { name, args } => {
            if args.len() > p::MAX_ARGS {
                return Err(too_large());
            }
            p::check_id(name, "job name").map_err(HostError::InvalidInput)?;
        }
        // Forecasts: the rules of a want, and what the decoder would refuse.
        // The engine checks an answer against the plugin's jobs.
        p::Request::ForecastAsk(want) => {
            p::check_forecast_want(want).map_err(HostError::InvalidInput)?;
        }
        p::Request::ForecastAnswer { offers, .. } => {
            if offers.len() > p::MAX_OFFER_ITEMS
                || offers.iter().any(|o| o.args.len() > p::MAX_ARGS)
            {
                return Err(too_large());
            }
        }
        p::Request::ForecastGet { offer, .. } => {
            p::check_short_id(offer, "offer id").map_err(HostError::InvalidInput)?;
        }
        p::Request::PickFile { title, extensions } => {
            if extensions.len() > p::MAX_EXTENSIONS {
                return Err(too_large());
            }
            p::check_pick_file(title, extensions).map_err(HostError::InvalidInput)?;
        }
        p::Request::Fetch(f) | p::Request::StartFetch(f) => {
            if f.headers.len() > p::MAX_REQUEST_HEADERS || f.body.len() > p::MAX_FETCH_BODY {
                return Err(too_large());
            }
            p::check_fetch(f).map_err(HostError::InvalidInput)?;
        }
        // The ids a plugin chooses. The engine answers a bad one with
        // `invalid-input` too; the host says so before anything is sent.
        p::Request::SetLayer(d) => {
            p::check_id(&d.layer, "layer").map_err(HostError::InvalidInput)?;
            p::check_layer_times(d.features.len(), d.times.len())
                .map_err(HostError::InvalidInput)?;
        }
        p::Request::LayerPart(d) => {
            p::check_id(&d.layer, "layer").map_err(HostError::InvalidInput)?;
            p::check_layer_times(d.features.len(), d.times.len())
                .map_err(HostError::InvalidInput)?;
        }
        p::Request::LayerCommit { layer, .. } | p::Request::RemoveLayer(layer) => {
            p::check_id(layer, "layer").map_err(HostError::InvalidInput)?;
        }
        p::Request::SetPanel { panel, .. } | p::Request::UpdateNode { panel, .. } => {
            p::check_id(panel, "panel").map_err(HostError::InvalidInput)?;
        }
        // Lists the decoder would refuse are answered here. The engine says
        // how many buttons and characters there may be.
        p::Request::SetChartButtons(buttons) => {
            let fits = |b: &p::ChartButton| {
                b.label.len() <= p::MAX_BUTTON_CELLS && b.label.iter().all(cell_fits)
            };
            if buttons.len() > p::MAX_OFFER_ITEMS || !buttons.iter().all(fits) {
                return Err(too_large());
            }
        }
        p::Request::FieldsShow(list) => {
            if list.len() > p::MAX_SHOWN_FIELDS {
                return Err(too_large());
            }
            for s in list.iter() {
                p::check_short_id(&s.field, "field id").map_err(HostError::InvalidInput)?;
            }
        }
        p::Request::OpenPanel(panel) => {
            p::check_id(panel, "panel").map_err(HostError::InvalidInput)?;
        }
        // Fields: the numbers and counts of a sample or a read. (A field
        // sent in parts is checked whole by `field_upload` before part 0.)
        p::Request::FieldsSample {
            ids,
            points,
            time_ms: _,
        } => {
            if ids.len() > p::MAX_SAMPLE_FIELDS || points.len() > p::MAX_SAMPLE_POINTS {
                return Err(too_large());
            }
            for id in ids.iter() {
                p::check_short_id(id, "field id").map_err(HostError::InvalidInput)?;
            }
            for pt in points.iter() {
                p::check_field_point(pt.lat_deg, pt.lon_deg)?;
            }
        }
        p::Request::FieldsRead {
            id,
            area,
            from_ms,
            to_ms,
            ..
        } => {
            p::check_short_id(id, "field id").map_err(HostError::InvalidInput)?;
            p::check_bbox(area, "the area")?;
            if from_ms > to_ms {
                return Err(HostError::InvalidInput("from-ms is above to-ms".into()));
            }
        }
        p::Request::FieldRemove(id) => {
            p::check_short_id(id, "field id").map_err(HostError::InvalidInput)?;
        }
        p::Request::FieldRemoveDataset(d) => {
            p::check_dataset(d)?;
        }
        p::Request::ReadRoute(id) | p::Request::ReadMark(id) => {
            p::check_short_id(id, "id").map_err(HostError::InvalidInput)?;
        }
        p::Request::Notice(n) => {
            if n.title.chars().count() > p::MAX_NOTICE_TITLE_CHARS
                || n.text.chars().count() > p::MAX_NOTICE_TEXT_CHARS
            {
                return Err(HostError::InvalidInput(format!(
                    "title is at most {} and text at most {} characters",
                    p::MAX_NOTICE_TITLE_CHARS,
                    p::MAX_NOTICE_TEXT_CHARS
                )));
            }
        }
        p::Request::Propose(d) => {
            let n = match &d.data {
                p::ProposedData::NewRoute(r) => r.points.len().saturating_sub(p::MAX_ROUTE_POINTS),
                p::ProposedData::NewMarks(m) => m.len().saturating_sub(p::MAX_LISTED),
                p::ProposedData::NewTrack(t) => t.points.len().saturating_sub(p::MAX_ROUTE_POINTS),
                p::ProposedData::NewNamedRoute(r) => {
                    r.points.len().saturating_sub(p::MAX_ROUTE_POINTS)
                }
            };
            if n > 0 {
                return Err(too_large());
            }
            // A bad time or position in a route draft with named points is
            // the plugin's mistake: refused here, nothing is sent.
            if let p::ProposedData::NewNamedRoute(r) = &d.data {
                p::check_named_route(r).map_err(HostError::InvalidInput)?;
            }
        }
        _ => {}
    }
    let size = postcard::experimental::serialized_size(&*req).map_err(|_| too_large())?;
    let cap = match req {
        p::Request::SetPanel { .. } | p::Request::UpdateNode { .. } => MAX_PANEL_BYTES,
        _ => MAX_REQUEST_BYTES,
    };
    if size > cap {
        return Err(too_large());
    }
    Ok(())
}

/// `Offers` the decoders accept: the engine's `Loaded` must not be refused.
pub fn check_offers(o: &p::Offers) -> Result<(), String> {
    // The engine refuses these too (and stops that plugin); the checks are
    // the protocol's, so the two cannot differ.
    p::check_offer_strings(o)?;
    let ok = o.layers.len() <= p::MAX_OFFER_ITEMS
        && o.panels.len() <= p::MAX_OFFER_ITEMS
        && o.commands.len() <= p::MAX_OFFER_COMMANDS
        && o.wants.len() <= p::MAX_WANTS
        && o.settings_schema
            .as_ref()
            .is_none_or(|s| s.len() <= p::MAX_SETTINGS_BYTES);
    if ok {
        Ok(())
    } else {
        Err("the plugin offers more than the limits allow".to_string())
    }
}

/// A `Loaded` that fits in a frame: if the compiled bytes would make it too
/// large they are left out (the plugin loads, the engine just cannot keep the
/// compiled form).
pub fn fit_loaded(m: p::FromHost) -> p::FromHost {
    match m {
        p::FromHost::Loaded {
            plugin,
            offers,
            compiled: Some(bytes),
        } => {
            let bare = p::FromHost::Loaded {
                plugin: plugin.clone(),
                offers: offers.clone(),
                compiled: None,
            };
            let base = postcard::experimental::serialized_size(&bare).unwrap_or(usize::MAX);
            // Some(1) replaces None(1); then a length (at most 5) and the bytes.
            let total = base.saturating_add(5).saturating_add(bytes.len());
            if total > MAX_REQUEST_BYTES {
                bare
            } else {
                p::FromHost::Loaded {
                    plugin,
                    offers,
                    compiled: Some(bytes),
                }
            }
        }
        other => other,
    }
}

/// The message to put on the wire: itself if its body is within
/// `MAX_HOST_MSG_BODY`, else its short form (a failure that blames the
/// plugin). `None`: nothing can be sent (it is logged and dropped).
pub fn fit_body(m: p::FromHost) -> Option<p::FromHost> {
    let size = |m: &p::FromHost| postcard::experimental::serialized_size(m).unwrap_or(usize::MAX);
    if size(&m) <= MAX_REQUEST_BYTES {
        return Some(m);
    }
    shrink(m).filter(|s| size(s) <= MAX_REQUEST_BYTES)
}

/// A short stand-in for a message too large to send, or `None` if there is
/// none (then it is dropped, after being logged).
pub fn shrink(m: p::FromHost) -> Option<p::FromHost> {
    match m {
        p::FromHost::CallDone { id, .. } => Some(p::FromHost::CallDone {
            id,
            result: Err("result too large".to_string()),
        }),
        p::FromHost::Loaded { plugin, .. } => Some(p::FromHost::LoadFailed {
            plugin,
            text: "the plugin is too large to report".to_string(),
        }),
        p::FromHost::Fault { plugin, kind, .. } => Some(p::FromHost::Fault {
            plugin,
            kind,
            text: String::new(),
        }),
        p::FromHost::LoadFailed { plugin, .. } => Some(p::FromHost::LoadFailed {
            plugin,
            text: "load failed".to_string(),
        }),
        // A request that cannot be sent is the plugin's fault, not the
        // host's: the engine counts a strike against that plugin.
        p::FromHost::Request { plugin, .. } => Some(p::FromHost::Fault {
            plugin,
            kind: p::FaultKind::Trap,
            text: "a message of the plugin was too large".to_string(),
        }),
        _ => None,
    }
}

/// At most `n` chars of `s`, with control characters (and so line breaks)
/// replaced by a space: for text of a plugin that goes in a log line.
pub fn clean_text(s: &str, n: usize) -> String {
    truncate_chars(s, n)
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
            {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// At most `n` chars of `s`.
pub fn truncate_chars(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn node(child_count: u32) -> w::UiFlatNode {
        w::UiFlatNode {
            id: "n".into(),
            kind: w::UiKind::Column,
            child_count,
            off: None,
            hints: Vec::new(),
        }
    }

    /// A chain of `n` columns: each holds the next.
    fn chain(n: u32) -> Vec<w::UiFlatNode> {
        (0..n).map(|i| node(u32::from(i + 1 != n))).collect()
    }

    fn one(kind: w::UiKind) -> Vec<w::UiFlatNode> {
        vec![w::UiFlatNode {
            id: "n".into(),
            kind,
            child_count: 0,
            off: None,
            hints: Vec::new(),
        }]
    }

    fn series(points: Vec<(f64, f64)>) -> Vec<w::Series> {
        vec![w::Series {
            name: "s".into(),
            points,
        }]
    }

    fn lat_lon(lat: f64, lon: f64) -> w::LatLon {
        w::LatLon {
            lat_deg: lat,
            lon_deg: lon,
        }
    }

    fn data_table(c: w::Cell) -> w::UiKind {
        w::UiKind::DataTable(w::UiDataTable {
            columns: vec!["a".into()],
            rows: vec![vec![c]],
        })
    }

    fn area(s: f64, w_: f64, n: f64, e: f64) -> w::UiKind {
        w::UiKind::Area(w::UiArea {
            label: "a".into(),
            at: Some(w::GeoBox {
                south_deg: s,
                west_deg: w_,
                north_deg: n,
                east_deg: e,
            }),
        })
    }

    /// Bad data is the plugin's mistake: `invalid-input`, never `too-large`
    /// and never anything the engine would take for a broken host.
    fn refused_as_invalid(kind: w::UiKind) {
        let r = flat_to_tree(one(kind));
        assert!(matches!(r, Err(HostError::InvalidInput(_))), "{r:?}");
    }

    /// Over a limit the wire would refuse is the plugin's mistake, and never
    /// reaches the engine as a broken frame.
    #[test]
    fn long_reasons_hints_and_place_names_are_invalid_input() {
        let with = |off: Option<String>, hints: Vec<(String, String)>| {
            let mut v = one(w::UiKind::Column);
            v[0].off = off;
            v[0].hints = hints;
            flat_to_tree(v)
        };
        let hint = |n: usize, v: usize| vec![("n".repeat(n), "v".repeat(v))];
        let ok = with(Some("é".repeat(80)), hint(32, 64)).unwrap();
        assert_eq!(ok.off.as_deref(), Some("é".repeat(80).as_str()));
        assert_eq!(ok.hints, hint(32, 64));
        assert!(with(Some(String::new()), vec![hint(1, 1)[0].clone(); 8]).is_ok());
        for r in [
            with(Some("é".repeat(81)), vec![]),
            with(None, hint(33, 1)),
            with(None, hint(1, 65)),
            with(None, vec![hint(1, 1)[0].clone(); 9]),
        ] {
            assert!(matches!(r, Err(HostError::InvalidInput(_))), "{r:?}");
        }
        let named = |n: usize| {
            w::UiKind::Position(w::UiPosition {
                label: "p".into(),
                at: None,
                name: Some("x".repeat(n)),
            })
        };
        assert!(flat_to_tree(one(named(200))).is_ok());
        refused_as_invalid(named(201));
    }

    #[test]
    fn bad_numbers_positions_and_boxes_are_invalid_input() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            // The old Value, Number and chart, and the new cells and chart.
            refused_as_invalid(w::UiKind::Value(w::UiValue {
                label: "v".into(),
                number: bad,
                quantity: w::Quantity::Count,
            }));
            refused_as_invalid(w::UiKind::Number(w::UiNumber {
                label: "n".into(),
                value: 1.0,
                min: 0.0,
                max: bad,
                step: 1.0,
                quantity: w::Quantity::Count,
                slider: false,
            }));
            refused_as_invalid(w::UiKind::Chart(w::UiChart {
                kind: w::ChartKind::Line,
                x: w::Axis::DistanceNm,
                series: series(vec![(0.0, bad)]),
            }));
            refused_as_invalid(data_table(w::Cell::Number((bad, w::Quantity::Count))));
            refused_as_invalid(w::UiKind::DataChart(w::UiDataChart {
                kind: w::ChartKind::Line,
                x: w::Axis::DistanceNm,
                y: w::Quantity::HeightM,
                series: series(vec![(bad, 0.0)]),
            }));
            refused_as_invalid(area(bad, 0.0, 1.0, 1.0));
        }
        // Off the globe: a cell, a position node, and boxes.
        refused_as_invalid(data_table(w::Cell::Position(lat_lon(91.0, 0.0))));
        refused_as_invalid(data_table(w::Cell::Position(lat_lon(0.0, 181.0))));
        refused_as_invalid(w::UiKind::Position(w::UiPosition {
            label: "p".into(),
            at: Some(lat_lon(0.0, f64::NAN)),
            name: None,
        }));
        refused_as_invalid(area(0.0, 0.0, 91.0, 1.0));
        refused_as_invalid(area(0.0, -181.0, 1.0, 1.0));
        refused_as_invalid(area(0.0, 0.0, 1.0, 181.0));
        // South above north.
        refused_as_invalid(area(2.0, 0.0, 1.0, 1.0));
        // A progress bar that is not 0 to 1 or not a number.
        for bad in [f32::NAN, 1.5] {
            refused_as_invalid(w::UiKind::Progress(w::UiProgress {
                job: None,
                fraction: Some(bad),
                text: String::new(),
            }));
        }
    }

    #[test]
    fn times_outside_1970_to_9999_are_invalid_input() {
        let max = 253_402_300_799_999_i64;
        // The edges are fine.
        assert!(flat_to_tree(one(data_table(w::Cell::Time(0)))).is_ok());
        assert!(flat_to_tree(one(data_table(w::Cell::Time(max)))).is_ok());
        for bad in [-1, max + 1, i64::MAX, i64::MIN] {
            refused_as_invalid(data_table(w::Cell::Time(bad)));
            refused_as_invalid(w::UiKind::DateTime(w::UiDateTime {
                label: "t".into(),
                utc_ms: bad,
            }));
        }
        for bad in [-1.0, 1e18, 1e300] {
            refused_as_invalid(w::UiKind::Value(w::UiValue {
                label: "t".into(),
                number: bad,
                quantity: w::Quantity::TimeUtc,
            }));
            refused_as_invalid(data_table(w::Cell::Number((bad, w::Quantity::TimeUtc))));
            // The x axis of a time chart, old and new.
            refused_as_invalid(w::UiKind::Chart(w::UiChart {
                kind: w::ChartKind::Line,
                x: w::Axis::Time,
                series: series(vec![(bad, 1.0)]),
            }));
            refused_as_invalid(w::UiKind::DataChart(w::UiDataChart {
                kind: w::ChartKind::Line,
                x: w::Axis::Time,
                y: w::Quantity::Count,
                series: series(vec![(bad, 1.0)]),
            }));
            // A time on the y axis.
            refused_as_invalid(w::UiKind::DataChart(w::UiDataChart {
                kind: w::ChartKind::Line,
                x: w::Axis::DistanceNm,
                y: w::Quantity::TimeUtc,
                series: series(vec![(1.0, bad)]),
            }));
        }
        // The same numbers are fine where they are not times.
        assert!(
            flat_to_tree(one(w::UiKind::Value(w::UiValue {
                label: "v".into(),
                number: 1e18,
                quantity: w::Quantity::Count,
            })))
            .is_ok()
        );
        assert!(
            flat_to_tree(one(w::UiKind::Chart(w::UiChart {
                kind: w::ChartKind::Line,
                x: w::Axis::DistanceNm,
                series: series(vec![(1e18, 1e18)]),
            })))
            .is_ok()
        );
    }

    #[test]
    fn good_data_passes() {
        for kind in [
            data_table(w::Cell::Number((1.5, w::Quantity::SpeedMps))),
            data_table(w::Cell::Time(1_700_000_000_000)),
            data_table(w::Cell::Position(lat_lon(-90.0, 180.0))),
            data_table(w::Cell::Text("x".into())),
            // A box across 180 degrees: west above east.
            area(-1.0, 179.0, 1.0, -179.0),
            w::UiKind::Area(w::UiArea {
                label: "a".into(),
                at: None,
            }),
            w::UiKind::Value(w::UiValue {
                label: "t".into(),
                number: 1_700_000_000_000.0,
                quantity: w::Quantity::TimeUtc,
            }),
            w::UiKind::Progress(w::UiProgress {
                job: None,
                fraction: Some(1.0),
                text: String::new(),
            }),
        ] {
            assert!(flat_to_tree(one(kind)).is_ok());
        }
    }

    #[test]
    fn bad_data_deep_in_a_tree_is_found() {
        // The bad node is the last of many, under a parent.
        let mut flat = vec![node(3)];
        flat.push(node(0));
        flat.push(node(0));
        flat.push(w::UiFlatNode {
            id: "bad".into(),
            kind: w::UiKind::Value(w::UiValue {
                label: "v".into(),
                number: f64::NAN,
                quantity: w::Quantity::Count,
            }),
            child_count: 0,
            off: None,
            hints: Vec::new(),
        });
        assert!(matches!(
            flat_to_tree(flat),
            Err(HostError::InvalidInput(_))
        ));
    }

    fn invalid(r: Result<(), HostError>) -> bool {
        matches!(r, Err(HostError::InvalidInput(_)))
    }

    #[test]
    fn bad_values_in_requests_are_invalid_input() {
        let ll = |lat_deg, lon_deg| p::LatLon { lat_deg, lon_deg };
        for bad in [
            ll(f64::NAN, 0.0),
            ll(0.0, f64::INFINITY),
            ll(91.0, 0.0),
            ll(0.0, -180.5),
        ] {
            assert!(invalid(check_request(&mut p::Request::ReadVariation(bad))));
        }
        assert!(check_request(&mut p::Request::ReadVariation(ll(-90.0, 180.0))).is_ok());
        let marks = |s: f64, w: f64, n: f64, e: f64| p::Request::ReadMarksInBox {
            south_deg: s,
            west_deg: w,
            north_deg: n,
            east_deg: e,
            max: 10,
        };
        for mut bad in [
            marks(f64::NAN, 0.0, 1.0, 1.0),
            marks(0.0, f64::NEG_INFINITY, 1.0, 1.0),
            marks(0.0, 0.0, 90.5, 1.0),
            marks(0.0, 0.0, 1.0, 181.0),
        ] {
            assert!(invalid(check_request(&mut bad)));
        }
        // West above east crosses 180 degrees; south above north is never a
        // box.
        assert!(check_request(&mut marks(-1.0, 179.0, 1.0, -179.0)).is_ok());
        assert!(invalid(check_request(&mut marks(2.0, 0.0, 1.0, 1.0))));
        let progress = |f: Option<f32>| p::Request::Progress {
            job: 1,
            fraction: f,
            text: String::new(),
        };
        for bad in [f32::NAN, f32::INFINITY, 1.5, 1.00001, -0.5, -0.00001] {
            assert!(
                invalid(check_request(&mut progress(Some(bad)))),
                "{bad} is refused"
            );
        }
        for good in [None, Some(0.0), Some(0.5), Some(1.0)] {
            assert!(check_request(&mut progress(good)).is_ok());
        }
        // A float overshoot of at most 1e-6 is clamped, not refused.
        for (given, kept) in [(1.000_000_1_f32, 1.0), (-0.000_000_1, 0.0)] {
            let mut r = progress(Some(given));
            assert!(check_request(&mut r).is_ok());
            assert_eq!(r, progress(Some(kept)));
        }
    }

    fn fetch(url: &str, headers: Vec<(String, String)>, to_file: Option<String>) -> p::Request {
        p::Request::Fetch(p::FetchRequest {
            method: p::HttpMethod::Get,
            url: url.into(),
            headers,
            body: vec![],
            to_file,
        })
    }

    #[test]
    fn bad_ids_and_strings_in_requests_are_invalid_input() {
        let feature_layer = |id: &str| {
            p::Request::SetLayer(p::LayerData {
                times: Vec::new(),
                layer: id.into(),
                features: vec![],
            })
        };
        let long = "x".repeat(p::MAX_ID_BYTES + 1);
        for bad in ["", long.as_str(), "a\nb", "a\u{0}b"] {
            for mut r in [
                feature_layer(bad),
                p::Request::RemoveLayer(bad.into()),
                p::Request::LayerCommit {
                    layer: bad.into(),
                    parts: 1,
                },
                p::Request::LayerPart(p::LayerPart {
                    times: Vec::new(),
                    layer: bad.into(),
                    seq: 0,
                    features: vec![],
                }),
                p::Request::SetPanel {
                    panel: bad.into(),
                    tree: p::UiNode::new("n", p::UiKind::Divider, vec![]),
                },
                p::Request::UpdateNode {
                    panel: bad.into(),
                    node: p::UiNode::new("n", p::UiKind::Divider, vec![]),
                },
            ] {
                assert!(invalid(check_request(&mut r)), "{bad:?}: {r:?}");
            }
        }
        assert!(check_request(&mut feature_layer("rings")).is_ok());
        // Read ids: only the length.
        assert!(invalid(check_request(&mut p::Request::ReadRoute(
            long.clone()
        ))));
        assert!(invalid(check_request(&mut p::Request::ReadMark(
            long.clone()
        ))));
        assert!(invalid(check_request(&mut p::Request::ReadTrack {
            id: long,
            from_utc_ms: None,
            to_utc_ms: None,
            max_points: 10
        })));
        assert!(check_request(&mut p::Request::ReadRoute("r1".into())).is_ok());
        // Fetch: URL, header name and value, file name.
        let url = format!("https://example.org/{}", "a".repeat(2048));
        assert!(invalid(check_request(&mut fetch(&url, vec![], None))));
        let h = |k: usize, v: usize| vec![("k".repeat(k), "v".repeat(v))];
        assert!(invalid(check_request(&mut fetch(
            "https://e.org/",
            h(257, 1),
            None
        ))));
        assert!(invalid(check_request(&mut fetch(
            "https://e.org/",
            h(1, 4097),
            None
        ))));
        assert!(invalid(check_request(&mut fetch(
            "https://e.org/",
            vec![],
            Some("f".repeat(256))
        ))));
        assert!(
            check_request(&mut fetch(
                "https://e.org/",
                h(256, 4096),
                Some("f".repeat(255))
            ))
            .is_ok()
        );
        // A file picker: title and extensions.
        let pick = |t: String, e: Vec<String>| p::Request::PickFile {
            title: t,
            extensions: e,
        };
        assert!(invalid(check_request(&mut pick("t".repeat(201), vec![]))));
        assert!(invalid(check_request(&mut pick(
            "t".into(),
            vec!["e".repeat(17)]
        ))));
        assert!(check_request(&mut pick("t".repeat(200), vec!["e".repeat(16)])).is_ok());
    }

    #[test]
    fn a_node_id_must_be_a_good_id() {
        let at = |id: &str| {
            vec![w::UiFlatNode {
                id: id.into(),
                kind: w::UiKind::Divider,
                child_count: 0,
                off: None,
                hints: Vec::new(),
            }]
        };
        for bad in ["", "a\tb", &"n".repeat(129)] {
            refused_flat(at(bad));
        }
        assert!(flat_to_tree(at("ok")).is_ok());
    }

    fn refused_flat(f: Vec<w::UiFlatNode>) {
        let r = flat_to_tree(f);
        assert!(matches!(r, Err(HostError::InvalidInput(_))), "{r:?}");
    }

    #[test]
    fn offers_with_a_control_character_are_refused() {
        let with = |layer: &str, panel: &str, command: &str| p::Offers {
            layers: vec![p::LayerInfo {
                id: layer.into(),
                name: "L".into(),
            }],
            panels: vec![p::PanelInfo {
                id: panel.into(),
                title: "P".into(),
                menu: true,
            }],
            commands: vec![p::CommandInfo {
                name: command.into(),
                title: "C".into(),
                effect: p::EffectClass::Computes,
                is_job: false,
                takes_position: false,
            }],
            settings_schema: None,
            wants: vec![],
        };
        assert!(check_offers(&with("l", "p", "c")).is_ok());
        for (l, pn, c) in [("l\n", "p", "c"), ("l", "p\u{7}", "c"), ("l", "p", "c\r")] {
            assert!(check_offers(&with(l, pn, c)).is_err(), "{l:?} {pn:?} {c:?}");
        }
    }

    #[test]
    fn a_panel_progress_bar_is_clamped_like_a_job_progress() {
        let bar = |f: f32| {
            one(w::UiKind::Progress(w::UiProgress {
                job: None,
                fraction: Some(f),
                text: String::new(),
            }))
        };
        let got = |f: f32| match &flat_to_tree(bar(f)).unwrap().kind {
            p::UiKind::Progress { fraction, .. } => *fraction,
            other => panic!("{other:?}"),
        };
        assert_eq!(got(1.000_000_1), Some(1.0));
        assert_eq!(got(-0.000_000_1), Some(0.0));
        assert_eq!(got(0.25), Some(0.25));
        assert!(flat_to_tree(bar(1.01)).is_err());
    }

    #[test]
    fn plugin_text_in_a_log_line_has_no_control_characters() {
        assert_eq!(clean_text("a\nb\r\x1b[31mc\td", 100), "a b  [31mc d");
        assert_eq!(clean_text("abcdef", 3), "abc");
        assert!(
            !clean_text("x\u{85}y\u{7f}z", 10)
                .chars()
                .any(char::is_control)
        );
        // Line and paragraph separators and bidi overrides too.
        assert_eq!(
            clean_text("a\u{2028}b\u{2029}c\u{202e}d\u{2066}e", 20),
            "a b c d e"
        );
    }

    #[test]
    fn the_refusal_is_logged_once_in_a_while() {
        use std::time::Duration;
        let log = RefusalLog::default();
        assert!(log.due(Duration::from_secs(1)));
        assert!(!log.due(Duration::from_secs(2)));
        assert!(!log.due(Duration::from_secs(10)));
        assert!(log.due(Duration::from_secs(12)));
    }

    #[test]
    fn tree_at_the_limits_is_accepted_and_over_is_refused() {
        assert!(flat_to_tree(chain(p::MAX_PANEL_DEPTH as u32)).is_ok());
        assert_eq!(
            flat_to_tree(chain(p::MAX_PANEL_DEPTH as u32 + 1)).unwrap_err(),
            HostError::TooLarge
        );
        // 2,000 nodes, flat under one root: ok; 2,001: too large.
        let wide = |n: u32| -> Vec<w::UiFlatNode> {
            let mut v = vec![node(n - 1)];
            v.extend((1..n).map(|_| node(0)));
            v
        };
        assert!(flat_to_tree(wide(p::MAX_PANEL_NODES as u32)).is_ok());
        assert_eq!(
            flat_to_tree(wide(p::MAX_PANEL_NODES as u32 + 1)).unwrap_err(),
            HostError::TooLarge
        );
        assert_eq!(
            flat_to_tree(chain(10_000)).unwrap_err(),
            HostError::TooLarge
        );
    }

    #[test]
    fn broken_trees_are_invalid_input() {
        assert!(matches!(
            flat_to_tree(vec![]),
            Err(HostError::InvalidInput(_))
        ));
        // A parent that never gets its child.
        assert!(matches!(
            flat_to_tree(vec![node(1)]),
            Err(HostError::InvalidInput(_))
        ));
        // Two roots.
        assert!(matches!(
            flat_to_tree(vec![node(0), node(0)]),
            Err(HostError::InvalidInput(_))
        ));
    }

    fn frame_decodes(req: &p::Request) -> bool {
        let msg = p::FromHost::Request {
            plugin: p::PluginId("org.example.plugin".into()),
            req: p::ReqId(1),
            request: req.clone(),
        };
        let mut buf = Vec::new();
        p::write_frame(&mut buf, &msg).is_ok()
            && p::read_frame::<_, p::FromHost>(&mut Cursor::new(buf)).is_ok()
    }

    #[test]
    fn what_the_checks_accept_the_engine_decoder_accepts() {
        // Notice at its limits.
        let mut n = p::Request::Notice(p::Notice {
            title: "t".repeat(p::MAX_NOTICE_TITLE_CHARS),
            text: "é".repeat(p::MAX_NOTICE_TEXT_CHARS),
            level: p::Level::Info,
            sound: false,
        });
        assert!(check_request(&mut n).is_ok());
        assert!(frame_decodes(&n));
        // A table at its limits.
        let table = p::UiNode::new(
            "t",
            p::UiKind::Table {
                columns: vec![String::new(); p::MAX_TABLE_COLUMNS],
                rows: vec![vec![String::new(); p::MAX_TABLE_COLUMNS]; p::MAX_TABLE_ROWS],
            },
            vec![],
        );
        let mut r = p::Request::SetPanel {
            panel: "main".into(),
            tree: table,
        };
        assert!(check_request(&mut r).is_ok());
        assert!(frame_decodes(&r));
        // A data table at its limits, of the cheapest cells on the wire and
        // the dearest in memory.
        for cell in [p::Cell::Time(0), p::Cell::Text(String::new())] {
            let table = p::UiNode::new(
                "t",
                p::UiKind::DataTable {
                    columns: vec![String::new(); p::MAX_TABLE_COLUMNS],
                    rows: vec![vec![cell.clone(); p::MAX_TABLE_COLUMNS]; p::MAX_TABLE_ROWS],
                },
                vec![],
            );
            let mut r = p::Request::SetPanel {
                panel: "main".into(),
                tree: table,
            };
            assert!(check_request(&mut r).is_ok());
            assert!(frame_decodes(&r), "500 x 64 data table of {cell:?}");
        }
        // One row over is refused here, before anything is sent, as a
        // plain error for the plugin (no strike).
        let data_table = |rows: usize| {
            vec![w::UiFlatNode {
                id: "t".into(),
                kind: w::UiKind::DataTable(w::UiDataTable {
                    columns: vec![],
                    rows: vec![vec![]; rows],
                }),
                child_count: 0,
                off: None,
                hints: Vec::new(),
            }]
        };
        assert!(flat_to_tree(data_table(p::MAX_TABLE_ROWS)).is_ok());
        assert!(flat_to_tree(data_table(p::MAX_TABLE_ROWS + 1)).is_err());
        // A layer with the most features.
        let feature = p::Feature {
            id: None,
            details: None,
            role: p::ColourRole::Primary,
            geometry: p::Geometry::Text {
                at: p::LatLon {
                    lat_deg: 1.0,
                    lon_deg: 2.0,
                },
                text: String::new(),
            },
        };
        // One message holds under 2 MiB: a layer with the most features is
        // too large for one (big layers come in parts, plan Task 14).
        let mut l = p::Request::SetLayer(p::LayerData {
            times: Vec::new(),
            layer: "l".into(),
            features: vec![feature.clone(); p::MAX_FEATURES],
        });
        assert!(check_request(&mut l).is_err());
        let mut l = p::Request::SetLayer(p::LayerData {
            times: Vec::new(),
            layer: "l".into(),
            features: vec![feature; 5_000],
        });
        assert!(check_request(&mut l).is_ok());
        assert!(frame_decodes(&l));
    }

    fn dot(i: usize) -> p::Feature {
        p::Feature {
            id: None,
            details: None,
            role: p::ColourRole::Primary,
            geometry: p::Geometry::Point {
                at: p::LatLon {
                    lat_deg: (i % 1000) as f64 * 0.01,
                    lon_deg: (i / 1000) as f64 * 0.01,
                },
                symbol: p::Symbol::Plugin(p::PluginSymbol::Dot),
                rotation_deg: 0.0,
                label: None,
            },
        }
    }

    fn polyline(points: usize) -> p::Feature {
        p::Feature {
            geometry: p::Geometry::Polyline {
                points: vec![
                    p::LatLon {
                        lat_deg: 1.0,
                        lon_deg: 2.0
                    };
                    points
                ],
                width_mm: 0.3,
                style: p::LineStyle::Solid,
                label: None,
            },
            ..dot(0)
        }
    }

    /// Each request as the engine's reader gets it: written as a frame the
    /// size of `fit_body`'s limit, read back with its 4 MiB per message.
    fn reaches_the_engine(req: &p::Request) -> bool {
        use std::os::unix::net::UnixStream;
        let msg = p::FromHost::Request {
            plugin: p::PluginId("org.example.a-long-plugin-id".into()),
            req: p::ReqId(1),
            request: req.clone(),
        };
        if fit_body(msg.clone()) != Some(msg.clone()) {
            return false;
        }
        let (a, b) = UnixStream::pair().unwrap();
        let w = std::thread::spawn(move || {
            let mut a = a;
            p::write_frame(&mut a, &msg).is_ok()
        });
        let got = p::read_frame_no_fds_measured::<p::FromHost>(&b, 4 << 20);
        w.join().unwrap() && got.is_ok()
    }

    #[test]
    fn a_layer_that_fits_goes_in_one_message() {
        let r = layer_requests(p::LayerData {
            times: Vec::new(),
            layer: "l".into(),
            features: (0..100).map(dot).collect(),
        })
        .unwrap();
        assert!(matches!(r.as_slice(), [p::Request::SetLayer(l)] if l.features.len() == 100));
    }

    #[test]
    fn a_big_layer_goes_in_parts_each_of_which_the_engine_reads() {
        // The most features: 200,000, which no single message can hold.
        let r = layer_requests(p::LayerData {
            times: Vec::new(),
            layer: "l".into(),
            features: (0..p::MAX_FEATURES).map(dot).collect(),
        })
        .unwrap();
        let Some((p::Request::LayerCommit { layer, parts }, body)) = r.split_last() else {
            panic!("no commit")
        };
        assert_eq!((layer.as_str(), *parts as usize), ("l", body.len()));
        assert!(body.len() > 1);
        let mut n = 0;
        for (i, q) in body.iter().enumerate() {
            let p::Request::LayerPart(part) = q else {
                panic!("not a part")
            };
            assert_eq!(part.seq as usize, i, "in order, from 0");
            n += part.features.len();
            assert!(reaches_the_engine(q), "part {i}");
        }
        assert_eq!(n, p::MAX_FEATURES, "nothing lost");
    }

    #[test]
    fn the_worst_parts_for_the_readers_cost_still_get_through() {
        // Features that are small on the wire and large in memory (empty
        // lines), and ones that are long (10,000 points).
        for f in [polyline(0), polyline(2), polyline(10_000)] {
            let n = if f == polyline(10_000) { 150 } else { 200_000 };
            let r = layer_requests(p::LayerData {
                times: Vec::new(),
                layer: "l".into(),
                features: vec![f; n],
            })
            .unwrap();
            for q in &r {
                assert!(reaches_the_engine(q), "{} requests", r.len());
            }
        }
    }

    #[test]
    fn over_32_mib_or_one_feature_too_big_for_a_part_is_too_large() {
        // 220 features of 10,000 points are about 35 MB.
        let r = layer_requests(p::LayerData {
            times: Vec::new(),
            layer: "l".into(),
            features: vec![polyline(10_000); 220],
        });
        assert_eq!(r, Err(HostError::TooLarge));
        let mut big = dot(0);
        big.details = Some("x".repeat(p::MAX_LAYER_PART_WIRE));
        let r = layer_requests(p::LayerData {
            times: Vec::new(),
            layer: "l".into(),
            features: vec![big],
        });
        assert_eq!(r, Err(HostError::TooLarge));
    }

    fn range(k: usize) -> p::TimeRange {
        p::TimeRange {
            from_ms: k as i64,
            to_ms: k as i64 + 5,
        }
    }

    #[test]
    fn a_timed_layer_in_parts_keeps_each_range_with_its_feature() {
        // The most features, each with a range: the parts are cut by the
        // size of both, every part reaches the engine, and the ranges follow
        // their features in order.
        let r = layer_requests(p::LayerData {
            layer: "l".into(),
            features: (0..p::MAX_FEATURES).map(dot).collect(),
            times: (0..p::MAX_FEATURES).map(range).collect(),
        })
        .unwrap();
        let Some((p::Request::LayerCommit { parts, .. }, body)) = r.split_last() else {
            panic!("no commit")
        };
        assert_eq!(*parts as usize, body.len());
        assert!(body.len() > 1);
        let mut n = 0;
        for (i, q) in body.iter().enumerate() {
            let p::Request::LayerPart(part) = q else {
                panic!("not a part")
            };
            assert_eq!(part.features.len(), part.times.len(), "part {i}");
            for (k, t) in part.times.iter().enumerate() {
                assert_eq!(*t, range(n + k));
            }
            n += part.features.len();
            assert!(reaches_the_engine(q), "part {i}");
        }
        assert_eq!(n, p::MAX_FEATURES, "nothing lost");
        // A small one stays in one message, ranges and all.
        let r = layer_requests(p::LayerData {
            layer: "l".into(),
            features: (0..10).map(dot).collect(),
            times: (0..10).map(range).collect(),
        })
        .unwrap();
        assert!(
            matches!(r.as_slice(), [p::Request::SetLayer(l)] if l.times.len() == 10 && l.features.len() == 10)
        );
    }

    #[test]
    fn a_timed_layer_is_held_to_the_same_32_mib_cap() {
        // 220 features of 10,000 points are about 35 MB, as in the plain test.
        let r = layer_requests(p::LayerData {
            layer: "l".into(),
            features: vec![polyline(10_000); 220],
            times: (0..220).map(range).collect(),
        });
        assert_eq!(r, Err(HostError::TooLarge));
        // One that is under it goes, in parts, each of which the engine reads.
        let r = layer_requests(p::LayerData {
            layer: "l".into(),
            features: vec![polyline(10_000); 150],
            times: (0..150).map(range).collect(),
        })
        .unwrap();
        for q in &r {
            assert!(reaches_the_engine(q), "{} requests", r.len());
        }
    }

    #[test]
    fn ranges_that_do_not_match_the_features_are_refused_and_nothing_is_sent() {
        for (features, times) in [(5usize, 4usize), (5, 6), (0, 1)] {
            let r = layer_requests(p::LayerData {
                layer: "l".into(),
                features: (0..features).map(dot).collect(),
                times: (0..times).map(range).collect(),
            });
            assert!(matches!(r, Err(HostError::InvalidInput(_))), "{r:?}");
        }
        // The same wall for a request that is ready to send.
        let mut req = p::Request::SetLayer(p::LayerData {
            layer: "l".into(),
            features: vec![dot(1), dot(2)],
            times: vec![range(1)],
        });
        assert!(matches!(
            check_request(&mut req),
            Err(HostError::InvalidInput(_))
        ));
        let mut req = p::Request::LayerPart(p::LayerPart {
            layer: "l".into(),
            seq: 0,
            features: vec![dot(1)],
            times: vec![range(1), range(2)],
        });
        assert!(matches!(
            check_request(&mut req),
            Err(HostError::InvalidInput(_))
        ));
        // A bad range itself goes to the engine, which leaves that feature
        // out and keeps the layer (as it does for a bad coordinate).
        let mut req = p::Request::SetLayer(p::LayerData {
            layer: "l".into(),
            features: vec![dot(1)],
            times: vec![p::TimeRange {
                from_ms: 9,
                to_ms: 3,
            }],
        });
        assert!(check_request(&mut req).is_ok());
    }

    fn offers() -> p::Offers {
        p::Offers {
            layers: vec![],
            panels: vec![],
            commands: vec![],
            settings_schema: None,
            wants: vec![],
        }
    }

    #[test]
    fn oversize_loaded_loses_its_compiled_bytes_not_the_plugin() {
        let loaded = |n: usize| p::FromHost::Loaded {
            plugin: p::PluginId("a".into()),
            offers: offers(),
            compiled: Some(vec![0u8; n]),
        };
        // Just under the cap stays; over it, the bytes go.
        let ok = fit_loaded(loaded(MAX_REQUEST_BYTES - 100));
        assert!(matches!(
            ok,
            p::FromHost::Loaded {
                compiled: Some(_),
                ..
            }
        ));
        let big = fit_loaded(loaded(MAX_REQUEST_BYTES + 1));
        assert!(matches!(big, p::FromHost::Loaded { compiled: None, .. }));
        // What is kept really fits a frame.
        assert!(
            postcard::experimental::serialized_size(&ok).unwrap() <= p::MAX_FRAME_BYTES as usize
        );
    }

    #[test]
    fn what_fit_loaded_keeps_passes_the_engines_reader() {
        use std::io::Write;
        let loaded = |n: usize| p::FromHost::Loaded {
            plugin: p::PluginId("a".into()),
            offers: offers(),
            compiled: Some(vec![7u8; n]),
        };
        // The engine reads host frames with a 4 MiB decode budget.
        let through = |m: &p::FromHost| {
            let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
            let body = postcard::to_stdvec(m).unwrap();
            let mut w = a.try_clone().unwrap();
            let t = std::thread::spawn(move || {
                let _ = w.write_all(&(body.len() as u32).to_le_bytes());
                let _ = w.write_all(&body);
            });
            let r = p::read_frame_no_fds_measured::<p::FromHost>(&b, 4 * 1024 * 1024);
            drop(b);
            t.join().unwrap();
            r.map(|(m, _)| m)
        };
        for n in [
            1000,
            p::MAX_HOST_MSG_BODY - 1000,
            3 * 1024 * 1024,
            10 * 1024 * 1024,
        ] {
            let kept = fit_loaded(loaded(n));
            assert!(through(&kept).is_ok(), "{n} bytes of compiled code");
        }
        assert!(matches!(
            fit_loaded(loaded(3 * 1024 * 1024)),
            p::FromHost::Loaded { compiled: None, .. }
        ));
    }

    #[test]
    fn offers_with_long_strings_are_refused() {
        let mut o = offers();
        o.commands = (0..256)
            .map(|i| p::CommandInfo {
                name: format!("c{i}"),
                title: "t".repeat(20_000),
                effect: p::EffectClass::Computes,
                is_job: false,
                takes_position: false,
            })
            .collect();
        assert!(check_offers(&o).is_err());
        let mut o = offers();
        o.layers = vec![p::LayerInfo {
            id: "x".repeat(p::MAX_ID_BYTES + 1),
            name: "n".into(),
        }];
        assert!(check_offers(&o).is_err());
        let mut o = offers();
        o.panels = vec![p::PanelInfo {
            id: "p".into(),
            title: "t".repeat(p::MAX_LABEL_CHARS + 1),
            menu: true,
        }];
        assert!(check_offers(&o).is_err());
        let mut o = offers();
        o.panels = vec![p::PanelInfo {
            id: "p".repeat(p::MAX_ID_BYTES),
            title: "t".repeat(p::MAX_LABEL_CHARS),
            menu: true,
        }];
        assert!(check_offers(&o).is_ok());
    }

    #[test]
    fn the_writer_never_sends_a_body_over_the_limit() {
        let size = |m: &p::FromHost| postcard::experimental::serialized_size(m).unwrap();
        // Offers too big for one message: a load failure for that plugin.
        let mut o = offers();
        o.commands = (0..256)
            .map(|i| p::CommandInfo {
                name: format!("c{i}"),
                title: "t".repeat(20_000),
                effect: p::EffectClass::Computes,
                is_job: false,
                takes_position: false,
            })
            .collect();
        let loaded = p::FromHost::Loaded {
            plugin: p::PluginId("a".into()),
            offers: o,
            compiled: None,
        };
        assert!(size(&loaded) > p::MAX_HOST_MSG_BODY);
        let Some(p::FromHost::LoadFailed { plugin, .. }) = fit_body(loaded) else {
            panic!("a Loaded this big becomes a LoadFailed")
        };
        assert_eq!(plugin.0, "a");
        // A result too big: a too-large error.
        let big = p::FromHost::CallDone {
            id: p::CallId(3),
            result: Ok(p::CallOutput::Value(p::Value::Text("x".repeat(3 << 20)))),
        };
        assert!(matches!(
            fit_body(big),
            Some(p::FromHost::CallDone { result: Err(_), .. })
        ));
        // A request too big cannot shrink: it becomes a fault of its plugin.
        let req = p::FromHost::Request {
            plugin: p::PluginId("a".into()),
            req: p::ReqId(1),
            request: p::Request::Log(p::LogLine {
                level: p::LogLevel::Info,
                text: "x".repeat(3 << 20),
            }),
        };
        let Some(f @ p::FromHost::Fault { .. }) = fit_body(req) else {
            panic!("a Request this big becomes a Fault")
        };
        assert!(size(&f) < 1024);
        // Small ones pass through unchanged.
        let ok = p::FromHost::Pong { n: 1 };
        assert_eq!(fit_body(ok.clone()), Some(ok));
    }

    #[test]
    fn the_request_cap_is_the_protocol_limit() {
        assert_eq!(MAX_REQUEST_BYTES, p::MAX_HOST_MSG_BODY);
        let mut big = p::Request::Log(p::LogLine {
            level: p::LogLevel::Info,
            text: "x".repeat(3 * 1024 * 1024),
        });
        assert!(check_request(&mut big).is_err());
    }

    #[test]
    fn oversize_messages_have_a_short_form() {
        let done = p::FromHost::CallDone {
            id: p::CallId(4),
            result: Ok(p::CallOutput::Done),
        };
        assert!(matches!(
            shrink(done),
            Some(p::FromHost::CallDone { id: p::CallId(4), result: Err(t) }) if t == "result too large"
        ));
        let loaded = p::FromHost::Loaded {
            plugin: p::PluginId("a".into()),
            offers: offers(),
            compiled: None,
        };
        assert!(matches!(
            shrink(loaded),
            Some(p::FromHost::LoadFailed { .. })
        ));
        assert!(shrink(p::FromHost::Pong { n: 1 }).is_none());
    }

    #[test]
    fn over_limit_requests_are_refused_or_clamped() {
        let mut m = p::Request::ReadMarksInBox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 1.0,
            east_deg: 1.0,
            max: 5000,
        };
        check_request(&mut m).unwrap();
        assert!(matches!(m, p::Request::ReadMarksInBox { max: 300, .. }));
        let mut t = p::Request::ReadTrack {
            id: "x".into(),
            from_utc_ms: None,
            to_utc_ms: None,
            max_points: 1_000_000,
        };
        check_request(&mut t).unwrap();
        assert!(matches!(
            t,
            p::Request::ReadTrack {
                max_points: 10_000,
                ..
            }
        ));
        let mut page = p::Request::ReadTracks {
            page: 0,
            page_size: 101,
        };
        assert!(matches!(
            check_request(&mut page),
            Err(HostError::InvalidInput(_))
        ));
        let mut ok = p::Request::ReadTracks {
            page: 0,
            page_size: 100,
        };
        assert!(check_request(&mut ok).is_ok());
        let mut long = p::Request::Notice(p::Notice {
            title: "t".repeat(81),
            text: String::new(),
            level: p::Level::Info,
            sound: false,
        });
        assert!(check_request(&mut long).is_err());
        let mut huge_log = p::Request::Log(p::LogLine {
            level: p::LogLevel::Info,
            text: "x".repeat(MAX_REQUEST_BYTES + 1),
        });
        assert_eq!(
            check_request(&mut huge_log).unwrap_err(),
            HostError::TooLarge
        );
    }
    #[test]
    fn lists_the_decoder_would_refuse_are_too_large() {
        let ids = |n: usize| p::Cell::FieldHere(vec!["f".to_string(); n]);
        let button = |cells: Vec<p::Cell>| p::ChartButton {
            id: "b".into(),
            label: cells,
            level: p::Level::Info,
            opens: None,
            outside_only: false,
        };
        let check = |b: Vec<p::ChartButton>| check_request(&mut p::Request::SetChartButtons(b));
        let cell = p::Cell::Text("x".into());
        let most = button(vec![cell.clone(); p::MAX_BUTTON_CELLS]);
        assert_eq!(check(vec![most; 3]), Ok(()));
        let over = button(vec![cell.clone(); p::MAX_BUTTON_CELLS + 1]);
        assert_eq!(check(vec![over]), Err(p::HostError::TooLarge));
        let many = button(vec![ids(p::MAX_FIELD_HERE_IDS + 1)]);
        assert_eq!(check(vec![many]), Err(p::HostError::TooLarge));
        let buttons = vec![button(vec![]); p::MAX_OFFER_ITEMS + 1];
        assert_eq!(check(buttons), Err(p::HostError::TooLarge));

        let row = |detail: usize, value: Option<p::Cell>| p::UiRow {
            id: "r".into(),
            title: "r".into(),
            detail: vec![cell.clone(); detail],
            value,
            level: p::Level::Info,
        };
        let rows = |rows: Vec<p::UiRow>| {
            check_kind(&p::UiKind::Rows {
                label: String::new(),
                rows,
                selected: None,
            })
        };
        assert!(rows(vec![row(p::MAX_ROW_CELLS, None); p::MAX_UI_ROWS]).is_ok());
        assert!(rows(vec![row(0, None); p::MAX_UI_ROWS + 1]).is_err());
        assert!(rows(vec![row(p::MAX_ROW_CELLS + 1, None)]).is_err());
        assert!(rows(vec![row(0, Some(ids(p::MAX_FIELD_HERE_IDS + 1)))]).is_err());
    }
}
