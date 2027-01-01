// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Message and data types between the engine and the plugin host.
//!
//! Names follow the WIT package `dhruva:plugin` (Task 4 mirrors these).
//! Units are in the names: `_nm`, `_kn`, `_deg` (true), `_m`, `_ms` (UTC).
//!
//! None of these types is recursive except [`UiNode`], which is encoded flat
//! on the wire and dropped iteratively. Its derived `Clone`, `Debug` and
//! `PartialEq` do recurse: check [`crate::tree_depth`] before using them on a
//! tree that came from the host.

use crate::bounds::*;
use crate::fields::{FieldShow, MAX_LISTED_FIELDS, MAX_SAMPLE_BYTES};
use crate::{
    MAX_HINT_NAME_BYTES, MAX_HINT_VALUE_BYTES, MAX_HINTS, MAX_LABEL_CHARS, MAX_OFF_CHARS,
    MAX_PANEL_DEPTH, MAX_PANEL_NODES,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

// ---------------------------------------------------------------- ids

/// Reverse-DNS plugin id, at most 128 bytes (checked by the engine).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PluginId(#[serde(deserialize_with = "bytes_str::<_, MAX_PLUGIN_ID_BYTES>")] pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CallId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReqId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LatLon {
    pub lat_deg: f64,
    pub lon_deg: f64,
}

// ---------------------------------------------------------------- permissions, errors

/// What a plugin may ask for. `FieldsRead` and `ChartQuery` are granted and
/// revoked like the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    Position,
    RoutesRead,
    Notices,
    Propose,
    Files,
    Network,
    FieldsRead,
    ChartQuery,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HostError {
    NotAllowed,
    InvalidInput(String),
    RateLimited,
    TooLarge,
    Busy,
    /// For logs only: a plugin matches on the case, never on the words.
    Unavailable(String),
    /// For logs only, as [`Unavailable`](Self::Unavailable).
    Failed(String),
    /// There is no internet.
    Offline,
    /// It took too long.
    TimedOut,
    /// No room in the plugin's quota or on the disk.
    NoRoom,
    /// There is no such file.
    NotFound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaultKind {
    Trap,
    Deadline,
    OutOfMemory,
    StackOverflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub memory_bytes: u64,
    pub init_ms: u32,
    pub quick_ms: u32,
    /// The plugin's storage quota in bytes. 0: the plugin gets no data
    /// folder at all. The engine keeps the folder and the count; the host
    /// only passes the plugin's calls on.
    pub storage_bytes: u64,
}

// ---------------------------------------------------------------- engine -> host

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToHost {
    Hello {
        version: u16,
    },
    Load {
        plugin: PluginId,
        /// The component. Bytes are decoded in one step (same wire form as a
        /// `Vec<u8>`).
        #[serde(
            serialize_with = "ser_bytes",
            deserialize_with = "capped_bytes::<_, { crate::MAX_FRAME_BYTES as usize }>"
        )]
        wasm: Vec<u8>,
        #[serde(
            serialize_with = "ser_opt_bytes",
            deserialize_with = "opt_capped_bytes::<_, { crate::MAX_FRAME_BYTES as usize }>"
        )]
        compiled: Option<Vec<u8>>,
        limits: Limits,
        first_run: bool,
        #[serde(deserialize_with = "bytes_str::<_, MAX_SETTINGS_BYTES>")]
        settings_json: String,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_PERMISSIONS>")]
        permissions: Vec<Permission>,
    },
    Unload {
        plugin: PluginId,
    },
    Call {
        id: CallId,
        plugin: PluginId,
        call: Call,
    },
    Reply {
        req: ReqId,
        result: Result<Reply, HostError>,
    },
    Cancel {
        plugin: PluginId,
        job: u64,
    },
    Pause,
    Resume,
    Ping {
        n: u64,
    },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Call {
    Init,
    Event(Event),
    Ui {
        panel: String,
        node: String,
        action: UiAction,
    },
    Command {
        name: String,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_ARGS>")]
        args: Vec<(String, Value)>,
    },
    Job {
        job: u64,
        name: String,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_ARGS>")]
        args: Vec<(String, Value)>,
    },
    /// A chart time or field event, for a plugin that exports `time-guest`.
    TimeEvent(TimeEvent),
    /// A forecast event, for a plugin that exports `forecast-guest`.
    ForecastEvent(crate::forecast::ForecastEvent),
}

// ---------------------------------------------------------------- host -> engine

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FromHost {
    Hello {
        version: u16,
    },
    Loaded {
        plugin: PluginId,
        offers: Offers,
        #[serde(
            serialize_with = "ser_opt_bytes",
            deserialize_with = "opt_capped_bytes::<_, { crate::MAX_FRAME_BYTES as usize }>"
        )]
        compiled: Option<Vec<u8>>,
    },
    LoadFailed {
        plugin: PluginId,
        text: String,
    },
    CallDone {
        id: CallId,
        result: Result<CallOutput, String>,
    },
    Fault {
        plugin: PluginId,
        kind: FaultKind,
        text: String,
    },
    Request {
        plugin: PluginId,
        req: ReqId,
        request: Request,
    },
    Pong {
        n: u64,
    },
}

/// What a finished call returns (`run-command` and `run-job` give a value).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CallOutput {
    Done,
    Value(Value),
}

/// A plugin asking the engine for something (host interfaces of spec §7.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Log(LogLine),
    SetLayer(LayerData),
    RemoveLayer(String),
    SetPanel {
        panel: String,
        tree: UiNode,
    },
    UpdateNode {
        panel: String,
        node: UiNode,
    },
    Notice(Notice),
    Propose(DraftProposal),
    ReadFix,
    ReadRoutes,
    ReadRoute(String),
    /// Marks inside a box, nearest the box centre first. `max` above
    /// [`MAX_MARKS_IN_BOX`] is clamped by the engine. Answer: `Reply::Marks`.
    ReadMarksInBox {
        south_deg: f64,
        west_deg: f64,
        north_deg: f64,
        east_deg: f64,
        max: u16,
    },
    /// One mark by id. Answer: `Reply::Mark`.
    ReadMark(String),
    /// One page of the track list. Answer: `Reply::Tracks`.
    ReadTracks {
        page: u32,
        #[serde(deserialize_with = "capped_u16::<_, MAX_TRACKS_PAGE>")]
        page_size: u16,
    },
    /// Part of a track, thinned to at most `max_points` (the engine also
    /// caps it at [`MAX_READ_POINTS`]). Answer: `Reply::Track`.
    ReadTrack {
        id: String,
        from_utc_ms: Option<i64>,
        to_utc_ms: Option<i64>,
        max_points: u32,
    },
    /// The active route and follow status. Answer: `Reply::Active`.
    ReadActive {
        max_points: u32,
    },
    /// Magnetic variation at a point. Answer: `Reply::Variation`.
    ReadVariation(LatLon),
    Fetch(FetchRequest),
    /// Ask the person to pick a file. Answer: `Reply::Picked` or
    /// `Reply::Cancelled`. The engine keeps the file open (at most 4 per
    /// plugin) and the plugin refers to it by the `pick` number.
    PickFile {
        title: String,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_EXTENSIONS>")]
        extensions: Vec<String>,
    },
    /// Bytes of a file the person picked, from `offset`, at most `len` (at
    /// most [`MAX_FILE_PART_BYTES`](crate::MAX_FILE_PART_BYTES); fewer at the
    /// end of the file). Answer: `Reply::Bytes`.
    PickedRead {
        pick: u64,
        offset: u64,
        len: u32,
    },
    /// The plugin dropped its handle on a picked file. No answer.
    PickedClose {
        pick: u64,
    },
    /// The plugin's own data folder, by name (spec §10.3).
    Storage(StorageOp),
    Progress {
        job: u64,
        fraction: Option<f32>,
        text: String,
    },
    /// `jobs.start`: run one of the plugin's own jobs after the `on-ui`
    /// call that asks returns (spec §6.3). Answer: `Reply::JobStarted`, or
    /// `NotAllowed` (not in `on-ui`), `InvalidInput` (not an offered job, or
    /// the arguments do not fit) or `Busy` (a job is running or waiting).
    StartJob {
        #[serde(deserialize_with = "bytes_str::<_, 256>")]
        name: String,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_ARGS>")]
        args: Vec<(String, Value)>,
    },
    /// One part of a layer too big for one message (spec §6.6 allows
    /// 32 MiB; one message holds under 2 MiB). Part 0 opens the layer and
    /// drops any half-sent one; parts follow in order; nothing is shown
    /// until [`Request::LayerCommit`]. `SetLayer` stays the form for a layer
    /// that fits in one message.
    LayerPart(LayerPart),
    /// The last message of a layer sent in parts: `parts` is how many were
    /// sent. The engine checks the count, then replaces the layer.
    LayerCommit {
        layer: String,
        parts: u32,
    },
    /// `chart-query.check-segments`. Needs `Permission::ChartQuery`. More
    /// than [`MAX_CHECK_SEGMENTS`](crate::MAX_CHECK_SEGMENTS) segments is
    /// `TooLarge` (the decoder lets a little more through, so the engine
    /// says so itself). Answer: `Reply::ChartResults`.
    ChartCheck {
        #[serde(deserialize_with = "capped_vec::<_, _, { crate::MAX_CHECK_SEGMENTS_WIRE }>")]
        segments: Vec<crate::chart_query::ChartSegment>,
        options: crate::chart_query::ChartOptions,
    },
    /// `chart-query.safety-mask`. Needs `Permission::ChartQuery`. Answer:
    /// `Reply::ChartGrid`.
    ChartMask {
        area: crate::chart_query::MaskArea,
        cell_deg: f64,
        options: crate::chart_query::ChartOptions,
    },
    /// `chart-query.safety-depth-m`. Needs `Permission::ChartQuery`.
    /// Answer: `Reply::ChartDepth`.
    ChartSafetyDepth,
    /// One part of a field (`publish` or `replace`) too big for one
    /// message. Part 0 carries the head and opens the upload, dropping every
    /// older half-sent upload of the plugin (a plugin sends one field at a
    /// time); parts follow in order; nothing is stored until
    /// [`Request::FieldCommit`].
    FieldPart(crate::fields::FieldPart),
    /// The last message of a field sent in parts: `parts` is how many were
    /// sent. The engine checks the count and the values, then stores the
    /// field. Answer: `Reply::FieldId`.
    FieldCommit {
        upload: u32,
        parts: u32,
    },
    /// The host gives up a field it was sending (a part got an error): the
    /// engine drops the upload and the room it held. Always `Reply::Done`,
    /// also when there is no such upload.
    FieldAbort {
        upload: u32,
    },
    /// `list-fields`. Answer: `Reply::Fields`.
    FieldsList,
    /// One part of `read-grid`: the grids of a field cut to `area`, as
    /// `GridPart` number `part` (0 first; the answer says how many there
    /// are). `generation` is 0 for part 0 and the number part 0 gave for
    /// the others: a field that changed in between is `Busy`. Answer:
    /// `Reply::GridPart`.
    FieldsRead {
        #[serde(deserialize_with = "bytes_str::<_, 256>")]
        id: String,
        area: crate::fields::Bbox,
        from_ms: i64,
        to_ms: i64,
        part: u32,
        generation: u64,
    },
    /// `sample`. Answer: `Reply::Samples`.
    FieldsSample {
        #[serde(deserialize_with = "capped_vec::<_, _, 64>")]
        ids: Vec<String>,
        #[serde(deserialize_with = "capped_vec::<_, _, 20000>")]
        points: Vec<LatLon>,
        time_ms: i64,
    },
    /// `remove`. Answer: `Reply::Done`.
    FieldRemove(#[serde(deserialize_with = "bytes_str::<_, 256>")] String),
    /// `remove-dataset`. Answer: `Reply::Done`.
    FieldRemoveDataset(#[serde(deserialize_with = "bytes_str::<_, 256>")] String),
    /// `fields.show`: which of the plugin's fields the engine draws,
    /// replacing the last list. More than [`MAX_SHOWN_FIELDS`] is
    /// `TooLarge` (the decoder lets a few more through, so the engine says
    /// so itself).
    FieldsShow(#[serde(deserialize_with = "capped_vec::<_, _, MAX_OFFER_ITEMS>")] Vec<FieldShow>),
    /// `ui.set-chart-buttons`: the plugin's buttons on the chart, replacing
    /// the last list. More than [`MAX_CHART_BUTTONS`] is `TooLarge` (the
    /// decoder lets a few more through, so the engine says so itself).
    SetChartButtons(
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_OFFER_ITEMS>")] Vec<ChartButton>,
    ),
    /// `ui.open-panel`.
    OpenPanel(#[serde(deserialize_with = "bytes_str::<_, 256>")] String),
    /// `ui.close-panel`.
    ClosePanel,
    /// The host asks for `jobs.wait`: the oldest press waiting for the
    /// plugin, at once. Only while its job `job` runs. Answer:
    /// `Reply::Press`.
    NextPress {
        job: u64,
    },
    /// `net.start-fetch`: as `Fetch`, but the plugin does not wait, so the
    /// answer (`Reply::Fetched` or the error) comes whenever it is ready.
    /// Only in a job; one not answered when the job ends never is.
    StartFetch(FetchRequest),
    /// `forecasts.ask`. Needs `Permission::FieldsRead`. Answer:
    /// `Reply::ForecastAsked`.
    ForecastAsk(crate::forecast::ForecastWant),
    /// `forecasts.answer`. Answer: `Reply::Done`.
    ForecastAnswer {
        ask: u64,
        // The decoder lets a few more through, so the engine says so itself.
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_OFFER_ITEMS>")]
        offers: Vec<crate::forecast::ForecastOffer>,
    },
    /// `forecasts.get`, only inside `on-ui`. Needs `Permission::FieldsRead`.
    /// Answer: `Reply::Done`.
    ForecastGet {
        ask: u64,
        #[serde(deserialize_with = "bytes_str::<_, 256>")]
        offer: String,
    },
    /// `forecasts.cancel`. Answer: `Reply::Done`.
    ForecastCancel {
        ask: u64,
    },
}

/// A press in a panel or a chart button, taken by `jobs.wait`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelPress {
    #[serde(deserialize_with = "bytes_str::<_, 256>")]
    pub panel: String,
    #[serde(deserialize_with = "bytes_str::<_, 256>")]
    pub node: String,
    pub action: UiAction,
}

/// One call on the plugin's data folder (WIT `storage`). Names follow the
/// engine's rule (§10.3): 1 to 255 bytes, up to 8 parts joined by `/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StorageOp {
    /// Answer: `Reply::Bytes` (at most `len`, at most one part).
    Read {
        #[serde(deserialize_with = "bytes_str::<_, MAX_STORAGE_NAME_WIRE>")]
        name: String,
        offset: u64,
        len: u32,
    },
    /// Answer: `Reply::Done`.
    Write {
        #[serde(deserialize_with = "bytes_str::<_, MAX_STORAGE_NAME_WIRE>")]
        name: String,
        offset: u64,
        #[serde(
            serialize_with = "ser_bytes",
            deserialize_with = "capped_bytes::<_, { crate::MAX_FILE_PART_BYTES }>"
        )]
        data: Vec<u8>,
    },
    /// Answer: `Reply::Done`.
    SetSize {
        #[serde(deserialize_with = "bytes_str::<_, MAX_STORAGE_NAME_WIRE>")]
        name: String,
        size_bytes: u64,
    },
    /// Answer: `Reply::Size`.
    Size {
        #[serde(deserialize_with = "bytes_str::<_, MAX_STORAGE_NAME_WIRE>")]
        name: String,
    },
    /// Answer: `Reply::Stored`.
    List,
    /// Answer: `Reply::Done`.
    Remove {
        #[serde(deserialize_with = "bytes_str::<_, MAX_STORAGE_NAME_WIRE>")]
        name: String,
    },
    /// Answer: `Reply::Done`.
    Rename {
        #[serde(deserialize_with = "bytes_str::<_, MAX_STORAGE_NAME_WIRE>")]
        from: String,
        #[serde(deserialize_with = "bytes_str::<_, MAX_STORAGE_NAME_WIRE>")]
        to: String,
    },
}

/// One file in the data folder, as `list` gives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredFile {
    #[serde(deserialize_with = "bytes_str::<_, MAX_STORAGE_NAME_WIRE>")]
    pub name: String,
    pub size_bytes: u64,
}

/// The engine's answer to a [`Request`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    /// Nothing to return (log, layers, panels, notices, progress).
    Done,
    Fix(Option<FixData>),
    Routes(#[serde(deserialize_with = "capped_vec::<_, _, MAX_LISTED>")] Vec<RouteSummary>),
    Route(Option<RouteData>),
    Marks(#[serde(deserialize_with = "capped_vec::<_, _, MAX_MARKS_IN_BOX>")] Vec<MarkData>),
    Mark(Option<MarkData>),
    Tracks {
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_TRACKS_PAGE>")]
        items: Vec<TrackInfo>,
        /// All tracks, not only this page.
        total: u32,
    },
    Track(#[serde(deserialize_with = "read_track")] TrackData),
    Active {
        route: Option<ActiveRoute>,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_READ_POINTS>")]
        points: Vec<LatLon>,
        follow: Option<FollowStatus>,
    },
    /// Positive east, negative west.
    Variation {
        deg_east: f64,
    },
    /// A draft was queued; the id is the engine's.
    Proposed {
        draft: String,
    },
    Fetched {
        status: u16,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_RESPONSE_HEADERS>")]
        headers: Vec<(String, String)>,
        #[serde(deserialize_with = "capped_bytes::<_, MAX_FETCHED_BODY>")]
        body: Vec<u8>,
        file_bytes: Option<u64>,
    },
    /// Bytes of a file (a storage read or a picked-file read): at most
    /// [`MAX_FILE_PART_BYTES`](crate::MAX_FILE_PART_BYTES).
    Bytes(
        #[serde(
            serialize_with = "ser_bytes",
            deserialize_with = "capped_bytes::<_, { crate::MAX_FILE_PART_BYTES }>"
        )]
        Vec<u8>,
    ),
    /// The size of a stored file; `None`: no such file.
    Size(Option<u64>),
    /// The files in the data folder, by name.
    Stored(#[serde(deserialize_with = "capped_vec::<_, _, MAX_LISTED>")] Vec<StoredFile>),
    /// The file the person picked: the engine holds it open under `pick`.
    Picked {
        pick: u64,
        #[serde(deserialize_with = "bytes_str::<_, MAX_STORAGE_NAME_WIRE>")]
        name: String,
        size_bytes: u64,
    },
    /// The user cancelled the picker.
    Cancelled,
    /// The id of the field a commit stored (or kept, for a replace).
    FieldId(#[serde(deserialize_with = "bytes_str::<_, 256>")] String),
    /// The fields the plugin may see.
    Fields(
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_LISTED_FIELDS>")]
        Vec<crate::fields::FieldInfo>,
    ),
    /// One part of the answer to a read.
    GridPart(crate::fields::GridPart),
    /// The answer to a sample: one entry for each field asked, `f32`
    /// little-endian (one value a point, two for a vector, u then v).
    Samples(#[serde(deserialize_with = "capped_vec::<_, _, 64>")] Vec<SampleValues>),
    /// The answer to `ChartCheck`: one result for each segment, in order.
    ChartResults(
        #[serde(deserialize_with = "capped_vec::<_, _, { crate::MAX_CHECK_SEGMENTS }>")]
        Vec<crate::chart_query::SegmentResult>,
    ),
    /// The answer to `ChartMask`.
    ChartGrid(crate::chart_query::SafetyGrid),
    /// The answer to `ChartSafetyDepth`, in metres.
    ChartDepth(f64),
    /// The answer to `StartJob`: the id the engine gave the job. The job
    /// runs as `Call::Job` once the `on-ui` call that started it is done.
    JobStarted {
        job: u64,
    },
    /// The answer to `Request::NextPress`.
    Press(Option<PanelPress>),
    /// The answer to `ForecastAsk`: the number of the ask.
    ForecastAsked {
        ask: u64,
    },
}

/// The values one field gives in a sample, as `f32` little-endian bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SampleValues(
    #[serde(
        serialize_with = "ser_bytes",
        deserialize_with = "capped_bytes::<_, MAX_SAMPLE_BYTES>"
    )]
    pub Vec<u8>,
);

// ---------------------------------------------------------------- data

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Offers {
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_OFFER_ITEMS>")]
    pub layers: Vec<LayerInfo>,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_OFFER_ITEMS>")]
    pub panels: Vec<PanelInfo>,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_OFFER_COMMANDS>")]
    pub commands: Vec<CommandInfo>,
    /// JSON Schema subset (spec §9.7), at most 64 KiB.
    #[serde(deserialize_with = "opt_bytes_str::<_, MAX_SETTINGS_BYTES>")]
    pub settings_schema: Option<String>,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_WANTS>")]
    pub wants: Vec<EventKind>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerInfo {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelInfo {
    pub id: String,
    pub title: String,
    /// Listed in the app's menu.
    pub menu: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandInfo {
    pub name: String,
    pub title: String,
    pub effect: EffectClass,
    pub is_job: bool,
    pub takes_position: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectClass {
    Reads,
    Computes,
    Network,
    Proposes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EventKind {
    Fix,
    ActiveRoute,
    Follow,
    ColourMode,
    SettingsChanged,
    Paused,
    Resumed,
    DraftResult,
    /// Wanted by a plugin: it is sent `chart-time-changed` and
    /// `chart-time-now` ([`TimeEvent`]). The plugin must export `time-guest`.
    ChartTime,
    /// Wanted by a plugin: it is sent `field-dropped`, `field-replaced` and,
    /// with `fields-read`, `fields-changed` ([`TimeEvent`]). The plugin must export `time-guest`.
    FieldsChanged,
    /// Wanted by a plugin that can supply forecasts: it is sent `asked`
    /// ([`crate::forecast::ForecastEvent`]). The plugin must export
    /// `forecast-guest`.
    ForecastAsked,
}

/// Events of the interface `time-events`, delivered through the optional
/// export `time-guest` (a [`Call::TimeEvent`]). Not part of [`Event`], which
/// is frozen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TimeEvent {
    /// The chart time the person chose, in UTC.
    ChartTimeChanged(i64),
    /// The person went back to "now".
    ChartTimeNow,
    /// A field this plugin read was dropped by its publisher (the field id).
    FieldDropped(String),
    /// A field this plugin read was replaced by a new one (the field id).
    FieldReplaced(String),
    /// The list of fields changed by another plugin's doing.
    FieldsChanged,
}

/// Events the engine pushes to a plugin (stage 4 set, spec §7.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Fix(FixData),
    ActiveRoute(Option<String>),
    Follow(FollowState),
    ColourMode(ColourModeKind),
    SettingsChanged {
        #[serde(deserialize_with = "bytes_str::<_, MAX_SETTINGS_BYTES>")]
        settings_json: String,
    },
    Paused,
    Resumed,
    DraftResult {
        draft: String,
        approved: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FollowState {
    Off,
    Following,
    Arrived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColourModeKind {
    Day,
    Dusk,
    Night,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FixData {
    pub at: LatLon,
    pub cog_deg: Option<f64>,
    pub sog_kn: Option<f64>,
    pub accuracy_m: Option<f64>,
    pub utc_ms: i64,
    pub simulated: bool,
}

/// Plain values for command and job arguments and results. Not recursive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Position(LatLon),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogLine {
    pub level: LogLevel,
    pub text: String,
}

// ---- routes, marks, tracks (plain; no dependency on the engine)

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteData {
    pub name: String,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_ROUTE_POINTS>")]
    pub points: Vec<LatLon>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkData {
    /// The engine's id. Empty in a mark a plugin proposes.
    pub id: String,
    pub name: String,
    pub at: LatLon,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackData {
    pub name: String,
    /// `(utc_ms, position)`
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_ROUTE_POINTS>")]
    pub points: Vec<(i64, LatLon)>,
}

/// One row of the track list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackInfo {
    pub id: String,
    pub name: String,
    pub points: u32,
    pub length_nm: f64,
}

/// The active route in `Reply::Active` (not the same as [`RouteSummary`]: it
/// has the number of legs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveRoute {
    pub id: String,
    pub name: String,
    pub legs: u32,
    pub length_nm: f64,
}

/// Where the boat is on the active route.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowStatus {
    pub leg: u32,
    pub to_wp: String,
    pub dist_nm: f64,
    pub brg_deg: f64,
    pub xte_nm: f64,
}

/// A track read back: same wire form as [`TrackData`], but at most
/// [`MAX_READ_POINTS`] points.
#[derive(Deserialize)]
struct ReadTrackWire {
    name: String,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_READ_POINTS>")]
    points: Vec<(i64, LatLon)>,
}

fn read_track<'de, D: Deserializer<'de>>(d: D) -> Result<TrackData, D::Error> {
    let w = ReadTrackWire::deserialize(d)?;
    Ok(TrackData {
        name: w.name,
        points: w.points,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteSummary {
    pub id: String,
    pub name: String,
    pub length_nm: f64,
}

// ---- drafts, notices

/// What a plugin may propose in stage 4. No activate or arm kinds exist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ProposedData {
    NewRoute(RouteData),
    NewMarks(#[serde(deserialize_with = "capped_vec::<_, _, MAX_LISTED>")] Vec<MarkData>),
    NewTrack(TrackData),
    /// One route for a whole trip, every stop and via point a route point
    /// with its own name, note and time (`route-drafts`). Last: postcard
    /// numbers the cases, so the older ones keep their numbers.
    NewNamedRoute(NamedRouteData),
}

/// A point of a route draft: a stop or a via point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutePoint {
    pub at: LatLon,
    /// A stop's name; none for a via point (the engine numbers it).
    pub name: Option<String>,
    /// Plain text about this point, at most [`MAX_POINT_NOTE_CHARS`] chars
    /// (the engine cuts a longer one).
    pub note: Option<String>,
    /// When the boat is expected there, UTC ms, 1970 to 9999.
    pub eta_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedRouteData {
    pub name: String,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_ROUTE_POINTS>")]
    pub points: Vec<RoutePoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DraftProposal {
    pub data: ProposedData,
    /// Plugin text, shown quoted by the app (at most 300 chars).
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    Info,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    #[serde(deserialize_with = "chars_str::<_, MAX_NOTICE_TITLE_CHARS>")]
    pub title: String,
    #[serde(deserialize_with = "chars_str::<_, MAX_NOTICE_TEXT_CHARS>")]
    pub text: String,
    pub level: Level,
    pub sound: bool,
}

// ---- network

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HttpMethod {
    Get,
    Post,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FetchRequest {
    pub method: HttpMethod,
    pub url: String,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_REQUEST_HEADERS>")]
    pub headers: Vec<(String, String)>,
    #[serde(deserialize_with = "capped_bytes::<_, MAX_FETCH_BODY>")]
    pub body: Vec<u8>,
    /// Name in the plugin's data folder; the body then goes to the file.
    pub to_file: Option<String>,
}

// ---- layers

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColourRole {
    Primary,
    Secondary,
    Muted,
    Good,
    Caution,
    Danger,
    Ramp0,
    Ramp1,
    Ramp2,
    Ramp3,
    Ramp4,
    Ramp5,
    Ramp6,
    Ramp7,
    Ramp8,
    Ramp9,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PluginSymbol {
    Arrow,
    Barb,
    Dot,
    Cross,
    Flag,
    Boat,
}

/// A point symbol: one of the plugin set, or an S-52 symbol by its name
/// (`BOYCAN01`). The engine looks the name up in its library; a name it does
/// not know is drawn as a plugin `Dot` and counted (never a strike).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Symbol {
    Plugin(PluginSymbol),
    S52(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineStyle {
    Solid,
    Dash,
    Dot,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Geometry {
    Point {
        at: LatLon,
        symbol: Symbol,
        rotation_deg: f32,
        label: Option<String>,
    },
    Polyline {
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_FEATURE_POINTS>")]
        points: Vec<LatLon>,
        width_mm: f32,
        style: LineStyle,
        label: Option<String>,
    },
    Polygon {
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_FEATURE_POINTS>")]
        points: Vec<LatLon>,
        width_mm: f32,
        style: LineStyle,
        /// 0 = outline only; the engine caps it (spec §9.2).
        fill_alpha: u8,
    },
    Text {
        at: LatLon,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    pub id: Option<String>,
    /// Short details shown in the chart's object sheet.
    pub details: Option<String>,
    pub role: ColourRole,
    pub geometry: Geometry,
}

/// The time a feature of a time-based layer is shown, in UTC milliseconds:
/// from `from_ms` to `to_ms`, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeRange {
    pub from_ms: i64,
    pub to_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerData {
    pub layer: String,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_FEATURES>")]
    pub features: Vec<Feature>,
    /// Empty for a plain layer. For a time-based layer one range for each
    /// feature, in the same order (a different count is refused).
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_FEATURES>")]
    pub times: Vec<TimeRange>,
}

/// One part of a layer sent in parts (see [`Request::LayerPart`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerPart {
    pub layer: String,
    /// 0 for the first part, then 1, 2, … with no gap.
    pub seq: u32,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_FEATURES>")]
    pub features: Vec<Feature>,
    /// As [`LayerData::times`], for the features of this part. Every part
    /// of one layer is plain or every part is timed.
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_FEATURES>")]
    pub times: Vec<TimeRange>,
}

/// What a feature costs the engine's reader of one message: its wire size
/// plus the memory the decode budget is charged for (the feature itself and
/// its points). The host keeps each part under [`MAX_LAYER_PART_COST`] by
/// this measure, so the engine's reader (4 MiB per message) accepts it.
pub fn feature_cost(f: &Feature, wire_bytes: usize) -> usize {
    let points = match &f.geometry {
        Geometry::Polyline { points, .. } | Geometry::Polygon { points, .. } => points.len(),
        Geometry::Point { .. } | Geometry::Text { .. } => 0,
    };
    wire_bytes
        .saturating_add(std::mem::size_of::<Feature>())
        .saturating_add(points.saturating_mul(std::mem::size_of::<LatLon>()))
}

// ---- panels

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextStyle {
    Body,
    Caption,
    Heading,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quantity {
    DistanceNm,
    SpeedKn,
    BearingDegTrue,
    DepthM,
    PressureHpa,
    TemperatureC,
    DurationH,
    Count,
    /// An angle relative to the boat's heading, shown as port or starboard.
    /// Never converted to true or magnetic.
    AngleRelDeg,
    HeightM,
    RainMmH,
    Percent,
    /// Metres a second; the app shows it in the user's speed unit.
    SpeedMps,
    /// An instant (UTC ms since 1970), shown as a time of day in the
    /// user's zone.
    TimeUtc,
    DurationMin,
    /// Fuel.
    VolumeL,
    /// Fuel use.
    FlowLH,
}

/// A box in degrees. `west_deg` may be greater than `east_deg`: the box then
/// crosses 180 degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GeoBox {
    pub south_deg: f64,
    pub west_deg: f64,
    pub north_deg: f64,
    pub east_deg: f64,
}

/// One cell of a [`UiKind::DataTable`]. The app formats it in the user's
/// units, position format and time zone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Cell {
    Number(f64, Quantity),
    /// UTC ms.
    Time(i64),
    Position(LatLon),
    Text(String),
    /// An age the app keeps counting.
    Age(Age),
    /// The value of the first of these fields with data at the boat, else at
    /// mid-chart, at the chart time.
    FieldHere(#[serde(deserialize_with = "capped_vec::<_, _, MAX_FIELD_HERE_IDS>")] Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Age {
    /// UTC ms.
    pub since_ms: i64,
    /// Shown in the caution colour once older than this.
    pub old_after_ms: Option<u64>,
}

/// One row of a [`UiKind::Rows`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiRow {
    pub id: String,
    pub title: String,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_ROW_CELLS>")]
    pub detail: Vec<Cell>,
    pub value: Option<Cell>,
    pub level: Level,
}

/// A button on the chart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartButton {
    pub id: String,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_BUTTON_CELLS>")]
    pub label: Vec<Cell>,
    pub level: Level,
    /// The panel it opens. None: the press reaches `on-ui`.
    pub opens: Option<String>,
    /// Only shown when mid-chart is outside every field the plugin shows.
    pub outside_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartKind {
    Line,
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
/// What the x values of a chart are. On a `Time` axis they are UTC
/// milliseconds since 1970 (like `utc_ms`); on `DistanceNm` they are
/// nautical miles.
pub enum Axis {
    Time,
    DistanceNm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub name: String,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_SERIES_POINTS>")]
    pub points: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonStyle {
    Normal,
    Primary,
    Danger,
}

/// The fixed widget set of spec §9.7. Bounds are enforced by the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UiKind {
    Column,
    Row,
    Section {
        title: String,
    },
    Divider,
    Text {
        text: String,
        style: TextStyle,
    },
    Value {
        label: String,
        number: f64,
        quantity: Quantity,
    },
    Facts {
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_FACTS_ROWS>")]
        rows: Vec<(String, String)>,
    },
    Table {
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_TABLE_COLUMNS>")]
        columns: Vec<String>,
        #[serde(deserialize_with = "capped_rows::<_, MAX_TABLE_ROWS, MAX_TABLE_COLUMNS>")]
        rows: Vec<Vec<String>>,
    },
    Chart {
        kind: ChartKind,
        x: Axis,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_SERIES>")]
        series: Vec<Series>,
    },
    Progress {
        job: Option<u64>,
        fraction: Option<f32>,
        text: String,
    },
    Status {
        level: Level,
        text: String,
    },
    Toggle {
        label: String,
        on: bool,
    },
    Choice {
        label: String,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_CHOICE_OPTIONS>")]
        options: Vec<String>,
        selected: u32,
    },
    Number {
        label: String,
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        quantity: Quantity,
        slider: bool,
    },
    TextField {
        label: String,
        #[serde(deserialize_with = "chars_str::<_, MAX_TEXT_FIELD_CHARS>")]
        value: String,
        max_len: u32,
    },
    DateTime {
        label: String,
        utc_ms: i64,
    },
    Position {
        label: String,
        at: Option<LatLon>,
        /// Shown instead of the coordinates.
        #[serde(deserialize_with = "opt_chars_str::<_, MAX_LABEL_CHARS>")]
        name: Option<String>,
    },
    File {
        label: String,
        name: Option<String>,
    },
    Button {
        label: String,
        style: ButtonStyle,
    },
    /// A box on the chart, drawn or typed by the person.
    Area {
        label: String,
        at: Option<GeoBox>,
    },
    /// A table of typed cells (at most `MAX_TABLE_ROWS` rows).
    DataTable {
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_TABLE_COLUMNS>")]
        columns: Vec<String>,
        #[serde(deserialize_with = "capped_cells::<_, MAX_TABLE_ROWS, MAX_TABLE_COLUMNS>")]
        rows: Vec<Vec<Cell>>,
    },
    /// Like `Chart`, with the quantity of the y axis.
    DataChart {
        kind: ChartKind,
        x: Axis,
        y: Quantity,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_SERIES>")]
        series: Vec<Series>,
    },
    /// Rows a person picks from.
    Rows {
        label: String,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_UI_ROWS>")]
        rows: Vec<UiRow>,
        selected: Option<String>,
    },
}

/// The panel name a press on a plugin's button on a tapped place comes in
/// under, with the command as the node. A plugin may not offer a panel with
/// this id.
pub const PLACE_PANEL: &str = "chart-place";

/// A place a person picked on the chart: a point, or a mark with its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickedPlace {
    pub at: LatLon,
    #[serde(deserialize_with = "opt_chars_str::<_, MAX_LABEL_CHARS>")]
    pub name: Option<String>,
}

/// What a person did in a panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UiAction {
    Press,
    SetBool(bool),
    SetChoice(u32),
    SetNumber(f64),
    SetText(#[serde(deserialize_with = "chars_str::<_, MAX_TEXT_FIELD_CHARS>")] String),
    SetDateTime(i64),
    SetPosition(PickedPlace),
    /// The person drew or typed a box for an `Area` node.
    SetArea(GeoBox),
    /// The person picked the row with this id of a `Rows` node.
    PickRow(#[serde(deserialize_with = "bytes_str::<_, 256>")] String),
}

/// A node of a panel tree: `{ id, kind, children }`, whether it is off, and
/// display hints.
///
/// On the wire the tree is a flat pre-order list of
/// `(id, kind, child_count, off, hints)`,
/// so decoding a hostile, very deep tree cannot overflow the stack. `Drop` is
/// iterative for the same reason.
#[derive(Debug, Clone, PartialEq)]
pub struct UiNode {
    pub id: String,
    pub kind: UiKind,
    pub children: Vec<UiNode>,
    /// Set: this node and everything in it takes no action. The text says
    /// why (may be empty).
    pub off: Option<String>,
    /// `(name, value)` pairs about looks only. The app ignores what it does
    /// not know.
    pub hints: Vec<(String, String)>,
}

/// What of a node goes on the wire after its id, kind and child count.
#[derive(Deserialize)]
struct NodeExtras {
    #[serde(deserialize_with = "opt_chars_str::<_, MAX_OFF_CHARS>")]
    off: Option<String>,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_HINTS>")]
    hints: Vec<Hint>,
}

#[derive(Deserialize)]
struct Hint(
    #[serde(deserialize_with = "bytes_str::<_, MAX_HINT_NAME_BYTES>")] String,
    #[serde(deserialize_with = "bytes_str::<_, MAX_HINT_VALUE_BYTES>")] String,
);

impl UiNode {
    pub fn new(id: impl Into<String>, kind: UiKind, children: Vec<UiNode>) -> Self {
        UiNode {
            id: id.into(),
            kind,
            children,
            off: None,
            hints: Vec::new(),
        }
    }

    /// The same node, greyed out. `reason` may be empty.
    pub fn with_off(mut self, reason: impl Into<String>) -> Self {
        self.off = Some(reason.into());
        self
    }

    /// The same node with one more display hint.
    pub fn with_hint(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.hints.push((name.into(), value.into()));
        self
    }
}

impl Drop for UiNode {
    fn drop(&mut self) {
        let mut stack = std::mem::take(&mut self.children);
        while let Some(mut n) = stack.pop() {
            stack.append(&mut n.children);
        }
    }
}

impl Serialize for UiNode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeSeq};
        // Count first (iteratively): the sequence length goes in front.
        let mut count = 0usize;
        let mut todo = vec![self];
        while let Some(n) = todo.pop() {
            count += 1;
            todo.extend(n.children.iter());
        }
        let mut seq = s.serialize_seq(Some(count))?;
        let mut todo = vec![self];
        while let Some(n) = todo.pop() {
            let kids = u32::try_from(n.children.len())
                .map_err(|_| S::Error::custom("too many children"))?;
            seq.serialize_element(&(&n.id, &n.kind, kids, &n.off, &n.hints))?;
            todo.extend(n.children.iter().rev());
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for UiNode {
    /// Builds the tree as elements arrive (no intermediate list) and fails as
    /// soon as it has more than [`MAX_PANEL_NODES`] nodes or is deeper than
    /// [`MAX_PANEL_DEPTH`], so a hostile frame cannot grow memory or stack.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::{Error, SeqAccess, Visitor};
        use std::fmt;

        struct TreeVisitor;

        impl<'de> Visitor<'de> for TreeVisitor {
            type Value = UiNode;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a flat pre-order panel tree")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UiNode, A::Error> {
                // Each entry is a parent still waiting for children. A parent
                // is finished when it has all of them.
                let mut stack: Vec<(UiNode, u32)> = Vec::new();
                let mut root: Option<UiNode> = None;
                let mut count = 0usize;
                while let Some((id, kind, kids, extras)) =
                    seq.next_element::<(String, UiKind, u32, NodeExtras)>()?
                {
                    if root.is_some() {
                        return Err(A::Error::custom("extra nodes after the tree"));
                    }
                    count += 1;
                    if count > MAX_PANEL_NODES {
                        return Err(A::Error::custom("panel tree has too many nodes"));
                    }
                    let mut node = UiNode::new(id, kind, Vec::new());
                    node.off = extras.off;
                    node.hints = extras.hints.into_iter().map(|h| (h.0, h.1)).collect();
                    stack.push((node, kids));
                    if stack.len() > MAX_PANEL_DEPTH {
                        return Err(A::Error::custom("panel tree is too deep"));
                    }
                    while matches!(stack.last(), Some((_, 0))) {
                        let (node, _) = stack.pop().expect("checked non-empty");
                        match stack.last_mut() {
                            Some((parent, left)) => {
                                parent.children.push(node);
                                *left -= 1;
                            }
                            None => root = Some(node),
                        }
                    }
                }
                root.ok_or_else(|| A::Error::custom("incomplete tree"))
            }
        }

        d.deserialize_seq(TreeVisitor)
    }
}
