// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The WIT types (what a plugin sees) and the protocol types (what goes on
//! the socket) mirror each other one to one. These are the conversions, written
//! out so that a change to one side is a compile error here, not a silent
//! mismatch.

use crate::linker::bindings::dhruva::plugin::{
    chart_query as wc, fields as wf, forecasts as wfc, route_drafts, types as w,
};
use dhruva_plugin_protocol as p;

/// Both directions for an enum whose cases carry nothing.
macro_rules! unit_enum {
    ($w:ty, $p:ty, [$($v:ident),+ $(,)?]) => {
        impl From<$w> for $p {
            fn from(x: $w) -> $p {
                match x { $(<$w>::$v => <$p>::$v),+ }
            }
        }
        impl From<$p> for $w {
            fn from(x: $p) -> $w {
                match x { $(<$p>::$v => <$w>::$v),+ }
            }
        }
    };
}

unit_enum!(
    w::Permission,
    p::Permission,
    [
        Position, RoutesRead, Notices, Propose, Files, Network, FieldsRead, ChartQuery
    ]
);
unit_enum!(w::LogLevel, p::LogLevel, [Debug, Info, Warn, Error]);
unit_enum!(
    w::EffectClass,
    p::EffectClass,
    [Reads, Computes, Network, Proposes]
);
unit_enum!(
    w::EventKind,
    p::EventKind,
    [
        Fix,
        ActiveRoute,
        Follow,
        ColourMode,
        SettingsChanged,
        Paused,
        Resumed,
        DraftResult,
        ChartTime,
        FieldsChanged,
        ForecastAsked
    ]
);
unit_enum!(w::FollowState, p::FollowState, [Off, Following, Arrived]);
unit_enum!(w::ColourModeKind, p::ColourModeKind, [Day, Dusk, Night]);
unit_enum!(w::Level, p::Level, [Info, Warning]);
unit_enum!(w::HttpMethod, p::HttpMethod, [Get, Post]);
unit_enum!(
    w::ColourRole,
    p::ColourRole,
    [
        Primary, Secondary, Muted, Good, Caution, Danger, Ramp0, Ramp1, Ramp2, Ramp3, Ramp4, Ramp5,
        Ramp6, Ramp7, Ramp8, Ramp9
    ]
);
unit_enum!(
    w::PluginSymbol,
    p::PluginSymbol,
    [Arrow, Barb, Dot, Cross, Flag, Boat]
);
unit_enum!(w::LineStyle, p::LineStyle, [Solid, Dash, Dot]);
unit_enum!(
    w::TextStyle,
    p::TextStyle,
    [Body, Caption, Heading, Warning]
);
unit_enum!(
    w::Quantity,
    p::Quantity,
    [
        DistanceNm,
        SpeedKn,
        BearingDegTrue,
        DepthM,
        PressureHpa,
        TemperatureC,
        DurationH,
        Count,
        AngleRelDeg,
        HeightM,
        RainMmH,
        Percent,
        SpeedMps,
        TimeUtc,
        DurationMin,
        VolumeL,
        FlowLH
    ]
);
unit_enum!(w::ChartKind, p::ChartKind, [Line, Bar]);
unit_enum!(w::Axis, p::Axis, [Time, DistanceNm]);
unit_enum!(w::ButtonStyle, p::ButtonStyle, [Normal, Primary, Danger]);

// ---------------------------------------------------------------- small records

impl From<w::LatLon> for p::LatLon {
    fn from(x: w::LatLon) -> Self {
        p::LatLon {
            lat_deg: x.lat_deg,
            lon_deg: x.lon_deg,
        }
    }
}

impl From<p::LatLon> for w::LatLon {
    fn from(x: p::LatLon) -> Self {
        w::LatLon {
            lat_deg: x.lat_deg,
            lon_deg: x.lon_deg,
        }
    }
}

impl From<w::LogLine> for p::LogLine {
    fn from(x: w::LogLine) -> Self {
        p::LogLine {
            level: x.level.into(),
            text: x.text,
        }
    }
}

impl From<w::Value> for p::Value {
    fn from(x: w::Value) -> Self {
        match x {
            w::Value::Bool(b) => p::Value::Bool(b),
            w::Value::Int(i) => p::Value::Int(i),
            w::Value::Float(f) => p::Value::Float(f),
            w::Value::Text(t) => p::Value::Text(t),
            w::Value::Position(l) => p::Value::Position(l.into()),
        }
    }
}

impl From<p::Value> for w::Value {
    fn from(x: p::Value) -> Self {
        match x {
            p::Value::Bool(b) => w::Value::Bool(b),
            p::Value::Int(i) => w::Value::Int(i),
            p::Value::Float(f) => w::Value::Float(f),
            p::Value::Text(t) => w::Value::Text(t),
            p::Value::Position(l) => w::Value::Position(l.into()),
        }
    }
}

impl From<w::HostError> for p::HostError {
    fn from(x: w::HostError) -> Self {
        match x {
            w::HostError::NotAllowed => p::HostError::NotAllowed,
            w::HostError::InvalidInput(t) => p::HostError::InvalidInput(t),
            w::HostError::RateLimited => p::HostError::RateLimited,
            w::HostError::TooLarge => p::HostError::TooLarge,
            w::HostError::Busy => p::HostError::Busy,
            w::HostError::Unavailable(t) => p::HostError::Unavailable(t),
            w::HostError::Failed(t) => p::HostError::Failed(t),
            w::HostError::Offline => p::HostError::Offline,
            w::HostError::TimedOut => p::HostError::TimedOut,
            w::HostError::NoRoom => p::HostError::NoRoom,
            w::HostError::NotFound => p::HostError::NotFound,
        }
    }
}

impl From<p::HostError> for w::HostError {
    fn from(x: p::HostError) -> Self {
        match x {
            p::HostError::NotAllowed => w::HostError::NotAllowed,
            p::HostError::InvalidInput(t) => w::HostError::InvalidInput(t),
            p::HostError::RateLimited => w::HostError::RateLimited,
            p::HostError::TooLarge => w::HostError::TooLarge,
            p::HostError::Busy => w::HostError::Busy,
            p::HostError::Unavailable(t) => w::HostError::Unavailable(t),
            p::HostError::Failed(t) => w::HostError::Failed(t),
            p::HostError::Offline => w::HostError::Offline,
            p::HostError::TimedOut => w::HostError::TimedOut,
            p::HostError::NoRoom => w::HostError::NoRoom,
            p::HostError::NotFound => w::HostError::NotFound,
        }
    }
}

// ---------------------------------------------------------------- engine to plugin

impl From<p::FixData> for w::FixData {
    fn from(x: p::FixData) -> Self {
        w::FixData {
            at: x.at.into(),
            cog_deg: x.cog_deg,
            sog_kn: x.sog_kn,
            accuracy_m: x.accuracy_m,
            utc_ms: x.utc_ms,
            simulated: x.simulated,
        }
    }
}

impl From<p::Event> for w::Event {
    fn from(x: p::Event) -> Self {
        match x {
            p::Event::Fix(f) => w::Event::Fix(f.into()),
            p::Event::ActiveRoute(r) => w::Event::ActiveRoute(r),
            p::Event::Follow(s) => w::Event::Follow(s.into()),
            p::Event::ColourMode(m) => w::Event::ColourMode(m.into()),
            p::Event::SettingsChanged { settings_json } => w::Event::SettingsChanged(settings_json),
            p::Event::Paused => w::Event::Paused,
            p::Event::Resumed => w::Event::Resumed,
            p::Event::DraftResult { draft, approved } => {
                w::Event::DraftResult(w::DraftResult { draft, approved })
            }
        }
    }
}

impl From<p::UiAction> for w::UiAction {
    fn from(x: p::UiAction) -> Self {
        match x {
            p::UiAction::Press => w::UiAction::Press,
            p::UiAction::SetBool(b) => w::UiAction::SetBool(b),
            p::UiAction::SetChoice(i) => w::UiAction::SetChoice(i),
            p::UiAction::SetNumber(n) => w::UiAction::SetNumber(n),
            p::UiAction::SetText(t) => w::UiAction::SetText(t),
            p::UiAction::SetDateTime(ms) => w::UiAction::SetDateTime(ms),
            p::UiAction::SetPosition(l) => w::UiAction::SetPosition(w::PickedPlace {
                at: l.at.into(),
                name: l.name,
            }),
            p::UiAction::SetArea(b) => w::UiAction::SetArea(b.into()),
            p::UiAction::PickRow(id) => w::UiAction::PickRow(id),
        }
    }
}

impl From<p::RouteSummary> for w::RouteSummary {
    fn from(x: p::RouteSummary) -> Self {
        w::RouteSummary {
            id: x.id,
            name: x.name,
            length_nm: x.length_nm,
        }
    }
}

impl From<p::RouteData> for w::RouteData {
    fn from(x: p::RouteData) -> Self {
        w::RouteData {
            name: x.name,
            points: x.points.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<p::MarkData> for w::MarkData {
    fn from(x: p::MarkData) -> Self {
        w::MarkData {
            id: x.id,
            name: x.name,
            at: x.at.into(),
        }
    }
}

impl From<p::TrackData> for w::TrackData {
    fn from(x: p::TrackData) -> Self {
        w::TrackData {
            name: x.name,
            points: x.points.into_iter().map(|(t, l)| (t, l.into())).collect(),
        }
    }
}

impl From<p::TrackInfo> for w::TrackInfo {
    fn from(x: p::TrackInfo) -> Self {
        w::TrackInfo {
            id: x.id,
            name: x.name,
            points: x.points,
            length_nm: x.length_nm,
        }
    }
}

impl From<p::ActiveRoute> for w::ActiveRoute {
    fn from(x: p::ActiveRoute) -> Self {
        w::ActiveRoute {
            id: x.id,
            name: x.name,
            legs: x.legs,
            length_nm: x.length_nm,
        }
    }
}

impl From<p::FollowStatus> for w::FollowStatus {
    fn from(x: p::FollowStatus) -> Self {
        w::FollowStatus {
            leg: x.leg,
            to_wp: x.to_wp,
            dist_nm: x.dist_nm,
            brg_deg: x.brg_deg,
            xte_nm: x.xte_nm,
        }
    }
}

impl From<p::GeoBox> for w::GeoBox {
    fn from(x: p::GeoBox) -> Self {
        w::GeoBox {
            south_deg: x.south_deg,
            west_deg: x.west_deg,
            north_deg: x.north_deg,
            east_deg: x.east_deg,
        }
    }
}

impl From<w::GeoBox> for p::GeoBox {
    fn from(x: w::GeoBox) -> Self {
        p::GeoBox {
            south_deg: x.south_deg,
            west_deg: x.west_deg,
            north_deg: x.north_deg,
            east_deg: x.east_deg,
        }
    }
}

impl From<w::Cell> for p::Cell {
    fn from(x: w::Cell) -> Self {
        match x {
            w::Cell::Number((n, q)) => p::Cell::Number(n, q.into()),
            w::Cell::Time(ms) => p::Cell::Time(ms),
            w::Cell::Position(l) => p::Cell::Position(l.into()),
            w::Cell::Text(t) => p::Cell::Text(t),
            w::Cell::Age(a) => p::Cell::Age(p::Age {
                since_ms: a.since_ms,
                old_after_ms: a.old_after_ms,
            }),
            w::Cell::FieldHere(ids) => p::Cell::FieldHere(ids),
        }
    }
}

// ---------------------------------------------------------------- plugin to engine

impl From<w::MarkData> for p::MarkData {
    fn from(x: w::MarkData) -> Self {
        p::MarkData {
            id: x.id,
            name: x.name,
            at: x.at.into(),
        }
    }
}

impl From<w::RouteData> for p::RouteData {
    fn from(x: w::RouteData) -> Self {
        p::RouteData {
            name: x.name,
            points: x.points.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<w::TrackData> for p::TrackData {
    fn from(x: w::TrackData) -> Self {
        p::TrackData {
            name: x.name,
            points: x.points.into_iter().map(|(t, l)| (t, l.into())).collect(),
        }
    }
}

impl From<route_drafts::RoutePoint> for p::RoutePoint {
    fn from(x: route_drafts::RoutePoint) -> Self {
        p::RoutePoint {
            at: x.at.into(),
            name: x.name,
            note: x.note,
            eta_ms: x.eta_ms,
        }
    }
}

impl From<w::ProposedData> for p::ProposedData {
    fn from(x: w::ProposedData) -> Self {
        match x {
            w::ProposedData::NewRoute(r) => p::ProposedData::NewRoute(r.into()),
            w::ProposedData::NewMarks(m) => {
                p::ProposedData::NewMarks(m.into_iter().map(Into::into).collect())
            }
            w::ProposedData::NewTrack(t) => p::ProposedData::NewTrack(t.into()),
        }
    }
}

impl From<w::DraftProposal> for p::DraftProposal {
    fn from(x: w::DraftProposal) -> Self {
        p::DraftProposal {
            data: x.data.into(),
            note: x.note,
        }
    }
}

impl From<w::Notice> for p::Notice {
    fn from(x: w::Notice) -> Self {
        p::Notice {
            title: x.title,
            text: x.text,
            level: x.level.into(),
            sound: x.sound,
        }
    }
}

impl From<w::FetchRequest> for p::FetchRequest {
    fn from(x: w::FetchRequest) -> Self {
        p::FetchRequest {
            method: x.method.into(),
            url: x.url,
            headers: x.headers,
            body: x.body,
            to_file: x.to_file,
        }
    }
}

impl From<w::Symbol> for p::Symbol {
    fn from(x: w::Symbol) -> Self {
        match x {
            w::Symbol::Plugin(s) => p::Symbol::Plugin(s.into()),
            w::Symbol::S52(n) => p::Symbol::S52(n),
        }
    }
}

impl From<w::Geometry> for p::Geometry {
    fn from(x: w::Geometry) -> Self {
        match x {
            w::Geometry::Point(g) => p::Geometry::Point {
                at: g.at.into(),
                symbol: g.symbol.into(),
                rotation_deg: g.rotation_deg,
                label: g.label,
            },
            w::Geometry::Polyline(g) => p::Geometry::Polyline {
                points: g.points.into_iter().map(Into::into).collect(),
                width_mm: g.width_mm,
                style: g.style.into(),
                label: g.label,
            },
            w::Geometry::Polygon(g) => p::Geometry::Polygon {
                points: g.points.into_iter().map(Into::into).collect(),
                width_mm: g.width_mm,
                style: g.style.into(),
                fill_alpha: g.fill_alpha,
            },
            w::Geometry::Text(g) => p::Geometry::Text {
                at: g.at.into(),
                text: g.text,
            },
        }
    }
}

impl From<w::Feature> for p::Feature {
    fn from(x: w::Feature) -> Self {
        p::Feature {
            id: x.id,
            details: x.details,
            role: x.role.into(),
            geometry: x.geometry.into(),
        }
    }
}

impl From<w::UiKind> for p::UiKind {
    fn from(x: w::UiKind) -> Self {
        match x {
            w::UiKind::Column => p::UiKind::Column,
            w::UiKind::Row => p::UiKind::Row,
            w::UiKind::Section(title) => p::UiKind::Section { title },
            w::UiKind::Divider => p::UiKind::Divider,
            w::UiKind::Text(k) => p::UiKind::Text {
                text: k.text,
                style: k.style.into(),
            },
            w::UiKind::Value(k) => p::UiKind::Value {
                label: k.label,
                number: k.number,
                quantity: k.quantity.into(),
            },
            w::UiKind::Facts(rows) => p::UiKind::Facts { rows },
            w::UiKind::Table(k) => p::UiKind::Table {
                columns: k.columns,
                rows: k.rows,
            },
            w::UiKind::Chart(k) => p::UiKind::Chart {
                kind: k.kind.into(),
                x: k.x.into(),
                series: k
                    .series
                    .into_iter()
                    .map(|s| p::Series {
                        name: s.name,
                        points: s.points,
                    })
                    .collect(),
            },
            w::UiKind::Progress(k) => p::UiKind::Progress {
                job: k.job,
                fraction: k.fraction,
                text: k.text,
            },
            w::UiKind::Status(k) => p::UiKind::Status {
                level: k.level.into(),
                text: k.text,
            },
            w::UiKind::Toggle(k) => p::UiKind::Toggle {
                label: k.label,
                on: k.on,
            },
            w::UiKind::Choice(k) => p::UiKind::Choice {
                label: k.label,
                options: k.options,
                selected: k.selected,
            },
            w::UiKind::Number(k) => p::UiKind::Number {
                label: k.label,
                value: k.value,
                min: k.min,
                max: k.max,
                step: k.step,
                quantity: k.quantity.into(),
                slider: k.slider,
            },
            w::UiKind::TextField(k) => p::UiKind::TextField {
                label: k.label,
                value: k.value,
                max_len: k.max_len,
            },
            w::UiKind::DateTime(k) => p::UiKind::DateTime {
                label: k.label,
                utc_ms: k.utc_ms,
            },
            w::UiKind::Position(k) => p::UiKind::Position {
                label: k.label,
                at: k.at.map(Into::into),
                name: k.name,
            },
            w::UiKind::File(k) => p::UiKind::File {
                label: k.label,
                name: k.name,
            },
            w::UiKind::Button(k) => p::UiKind::Button {
                label: k.label,
                style: k.style.into(),
            },
            w::UiKind::Area(k) => p::UiKind::Area {
                label: k.label,
                at: k.at.map(Into::into),
            },
            w::UiKind::DataTable(k) => p::UiKind::DataTable {
                columns: k.columns,
                rows: k
                    .rows
                    .into_iter()
                    .map(|r| r.into_iter().map(Into::into).collect())
                    .collect(),
            },
            w::UiKind::DataChart(k) => p::UiKind::DataChart {
                kind: k.kind.into(),
                x: k.x.into(),
                y: k.y.into(),
                series: k
                    .series
                    .into_iter()
                    .map(|s| p::Series {
                        name: s.name,
                        points: s.points,
                    })
                    .collect(),
            },
            w::UiKind::Rows(k) => p::UiKind::Rows {
                label: k.label,
                rows: k.rows.into_iter().map(Into::into).collect(),
                selected: k.selected,
            },
        }
    }
}

impl From<w::UiRow> for p::UiRow {
    fn from(x: w::UiRow) -> Self {
        p::UiRow {
            id: x.id,
            title: x.title,
            detail: x.detail.into_iter().map(Into::into).collect(),
            value: x.value.map(Into::into),
            level: x.level.into(),
        }
    }
}

impl From<w::ChartButton> for p::ChartButton {
    fn from(x: w::ChartButton) -> Self {
        p::ChartButton {
            id: x.id,
            label: x.label.into_iter().map(Into::into).collect(),
            level: x.level.into(),
            opens: x.opens,
            outside_only: x.outside_only,
        }
    }
}

impl From<w::Offers> for p::Offers {
    fn from(x: w::Offers) -> Self {
        p::Offers {
            layers: x
                .layers
                .into_iter()
                .map(|l| p::LayerInfo {
                    id: l.id,
                    name: l.name,
                })
                .collect(),
            panels: x
                .panels
                .into_iter()
                .map(|l| p::PanelInfo {
                    id: l.id,
                    title: l.title,
                    menu: l.menu,
                })
                .collect(),
            commands: x
                .commands
                .into_iter()
                .map(|c| p::CommandInfo {
                    name: c.name,
                    title: c.title,
                    effect: c.effect.into(),
                    is_job: c.is_job,
                    takes_position: c.takes_position,
                })
                .collect(),
            settings_schema: x.settings_schema,
            wants: x.wants.into_iter().map(Into::into).collect(),
        }
    }
}

// ---------------------------------------------------------------- forecasts

impl From<wfc::Want> for p::ForecastWant {
    fn from(x: wfc::Want) -> Self {
        p::ForecastWant {
            area: x.area.into(),
            from_ms: x.from_ms,
            to_ms: x.to_ms,
            quantities: x.quantities.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<wfc::Offer> for p::ForecastOffer {
    fn from(x: wfc::Offer) -> Self {
        p::ForecastOffer {
            title: x.title,
            about: x.about,
            ends_ms: x.ends_ms,
            size_bytes: x.size_bytes,
            job: x.job,
            args: x.args.into_iter().map(|(n, v)| (n, v.into())).collect(),
        }
    }
}

// ---------------------------------------------------------------- fields

unit_enum!(
    wf::FieldQuantity,
    p::FieldQuantity,
    [
        WindMps,
        GustMps,
        PressureMslPa,
        CurrentMps,
        WaveHeightM,
        WaveDirMeanFromDeg,
        WaveDirPeakFromDeg,
        WavePeriodMeanS,
        WavePeriodPeakS,
        WindWaveHeightM,
        WindWaveDirFromDeg,
        WindWavePeriodS,
        SwellHeightM,
        SwellDirFromDeg,
        SwellPeriodS,
        RainRateKgM2S,
        AirTemperatureK,
        SeaTemperatureK,
        CapeJKg,
        CloudCoverPct
    ]
);

impl From<wf::Bbox> for p::Bbox {
    fn from(x: wf::Bbox) -> Self {
        p::Bbox {
            south_deg: x.south_deg,
            west_deg: x.west_deg,
            north_deg: x.north_deg,
            east_deg: x.east_deg,
        }
    }
}

impl From<p::Bbox> for wf::Bbox {
    fn from(x: p::Bbox) -> Self {
        wf::Bbox {
            south_deg: x.south_deg,
            west_deg: x.west_deg,
            north_deg: x.north_deg,
            east_deg: x.east_deg,
        }
    }
}

impl From<wf::FieldLevel> for p::FieldLevel {
    fn from(x: wf::FieldLevel) -> Self {
        match x {
            wf::FieldLevel::Surface => p::FieldLevel::Surface,
            wf::FieldLevel::HeightM(h) => p::FieldLevel::HeightM(h),
            wf::FieldLevel::LevelHpa(h) => p::FieldLevel::LevelHpa(h),
            wf::FieldLevel::Sequence(n) => p::FieldLevel::Sequence(n),
        }
    }
}

impl From<p::FieldLevel> for wf::FieldLevel {
    fn from(x: p::FieldLevel) -> Self {
        match x {
            p::FieldLevel::Surface => wf::FieldLevel::Surface,
            p::FieldLevel::HeightM(h) => wf::FieldLevel::HeightM(h),
            p::FieldLevel::LevelHpa(h) => wf::FieldLevel::LevelHpa(h),
            p::FieldLevel::Sequence(n) => wf::FieldLevel::Sequence(n),
        }
    }
}

impl From<wf::FieldMeta> for p::FieldMeta {
    fn from(x: wf::FieldMeta) -> Self {
        p::FieldMeta {
            dataset: x.dataset,
            quantity: x.quantity.into(),
            level: x.level.into(),
            part: x.part,
            run_time_ms: x.run_time_ms,
            valid_times_ms: x.valid_times_ms,
            source: x.source,
        }
    }
}

impl From<p::FieldMeta> for wf::FieldMeta {
    fn from(x: p::FieldMeta) -> Self {
        wf::FieldMeta {
            dataset: x.dataset,
            quantity: x.quantity.into(),
            level: x.level.into(),
            part: x.part,
            run_time_ms: x.run_time_ms,
            valid_times_ms: x.valid_times_ms,
            source: x.source,
        }
    }
}

impl From<p::FieldInfo> for wf::FieldInfo {
    fn from(x: p::FieldInfo) -> Self {
        wf::FieldInfo {
            id: x.id,
            publisher: x.publisher,
            meta: x.meta.into(),
            area: x.area.into(),
            columns: x.columns,
            rows: x.rows,
            shown: x.shown,
        }
    }
}

// ---------------------------------------------------------------- chart-query

impl From<wc::Segment> for p::ChartSegment {
    fn from(x: wc::Segment) -> Self {
        p::ChartSegment {
            from: x.from.into(),
            to: x.to.into(),
        }
    }
}

impl From<wc::CheckOptions> for p::ChartOptions {
    fn from(x: wc::CheckOptions) -> Self {
        p::ChartOptions {
            min_depth_m: x.min_depth_m,
            clearance_m: x.clearance_m,
        }
    }
}

impl From<wc::MaskArea> for p::MaskArea {
    fn from(x: wc::MaskArea) -> Self {
        p::MaskArea {
            south_deg: x.south_deg,
            west_deg: x.west_deg,
            north_deg: x.north_deg,
            east_deg: x.east_deg,
        }
    }
}

impl From<p::MaskArea> for wc::MaskArea {
    fn from(x: p::MaskArea) -> Self {
        wc::MaskArea {
            south_deg: x.south_deg,
            west_deg: x.west_deg,
            north_deg: x.north_deg,
            east_deg: x.east_deg,
        }
    }
}

impl From<p::SegmentClass> for wc::SegmentClass {
    fn from(x: p::SegmentClass) -> Self {
        match x {
            p::SegmentClass::Land => wc::SegmentClass::Land,
            p::SegmentClass::Shallow => wc::SegmentClass::Shallow,
            p::SegmentClass::Unknown => wc::SegmentClass::Unknown,
            p::SegmentClass::Clear => wc::SegmentClass::Clear,
        }
    }
}

impl From<p::SegmentResult> for wc::SegmentResult {
    fn from(x: p::SegmentResult) -> Self {
        wc::SegmentResult {
            class: x.class.into(),
            first_fail: x.first_fail.map(Into::into),
            base_map_only: x.base_map_only,
        }
    }
}

impl From<p::SafetyGrid> for wc::SafetyGrid {
    fn from(x: p::SafetyGrid) -> Self {
        wc::SafetyGrid {
            area: x.area.into(),
            cell_deg: x.cell_deg,
            columns: x.columns,
            rows: x.rows,
            cells: x.cells,
        }
    }
}
