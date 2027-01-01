// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The kit plays the engine: it runs the plugin host (the real one, on a
//! thread of this process) over a socket pair, answers what the plugin asks
//! from the fakes and keeps what the plugin publishes.

use crate::chart::ChartSet;
use crate::checks;
use crate::clock::FakeClock;
use crate::folder::{KitFolder, PickedFiles};
use crate::forecasts::ForecastRules;
use crate::jobs::{Doing, JobRules};
use crate::replies::RecordedReplies;
use crate::services::Services;
use crate::world::World;
use dhruva_plugin_host::testkit::Unstable;
use dhruva_plugin_host::{HostConfig, run};
use dhruva_plugin_protocol::{
    Call, CallId, CallOutput, DraftProposal, Event, EventKind, FaultKind, FixData, ForecastEvent,
    ForecastOffer, ForecastOffered, ForecastWant, FromHost, HostError, LatLon, Limits,
    MAX_LABEL_CHARS, Notice, Offers, PLACE_PANEL, PanelPress, Permission, PickedPlace, PluginId,
    Reply, Request, ToHost, UiAction, UiNode, Value, check_forecast_want, check_position,
    read_frame, write_frame,
};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Something the plugin published, with the fake clock's time.
#[derive(Debug, Clone, PartialEq)]
pub struct Stamped<T> {
    pub at_utc_ms: i64,
    pub value: T,
}

/// A draft the plugin proposed. A real engine asks a person; here nothing
/// happens until the test calls [`Kit::approve_draft`] or
/// [`Kit::reject_draft`].
#[derive(Debug, Clone, PartialEq)]
pub struct PublishedDraft {
    pub id: String,
    pub proposal: DraftProposal,
    pub at_utc_ms: i64,
}

/// Why a call into the plugin did not give a value.
#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    /// The plugin crashed, ran out of time, memory or stack. The host
    /// stopped it; later calls fail too. (The real engine would count a
    /// strike and restart it.)
    Fault { kind: FaultKind, text: String },
    /// The plugin answered with an error text (`Err(..)` of its function).
    Failed(String),
    /// The plugin does not offer a command with this name.
    NoSuchCommand(String),
    /// No answer within the kit's guard time ([`KitBuilder::call_timeout`]).
    /// A job with no cancel can end like this.
    TimedOut,
    /// The host thread ended.
    HostGone,
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallError::Fault { kind, text } => write!(f, "the plugin faulted ({kind:?}): {text}"),
            CallError::Failed(t) => write!(f, "the plugin answered with an error: {t}"),
            CallError::NoSuchCommand(n) => write!(f, "the plugin offers no command named {n:?}"),
            CallError::TimedOut => f.write_str("no answer from the plugin in time"),
            CallError::HostGone => f.write_str("the plugin host ended"),
        }
    }
}

impl std::error::Error for CallError {}

/// Why a plugin did not start.
#[derive(Debug, Clone, PartialEq)]
pub enum KitError {
    /// The test set something up wrongly (a bad chart file, a bad replies file).
    Setup(String),
    /// The host could not load or start the plugin. `fault` is set when the
    /// plugin itself crashed in `init`.
    LoadFailed {
        text: String,
        fault: Option<(FaultKind, String)>,
    },
    HostGone,
    TimedOut,
}

impl fmt::Display for KitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KitError::Setup(t) => write!(f, "kit setup: {t}"),
            KitError::LoadFailed { text, fault: None } => {
                write!(f, "the plugin did not load: {text}")
            }
            KitError::LoadFailed {
                text,
                fault: Some((k, t)),
            } => write!(f, "the plugin did not load ({k:?} fault: {t}): {text}"),
            KitError::HostGone => f.write_str("the plugin host ended"),
            KitError::TimedOut => f.write_str("the plugin did not load in time"),
        }
    }
}

impl std::error::Error for KitError {}

#[derive(Default)]
struct Published {
    layers: BTreeMap<String, dhruva_plugin_protocol::LayerData>,
    layer_sets: HashMap<String, u32>,
    parts: HashMap<
        String,
        (
            u32,
            Vec<dhruva_plugin_protocol::Feature>,
            Vec<dhruva_plugin_protocol::TimeRange>,
        ),
    >,
    panels: BTreeMap<String, UiNode>,
    buttons: Vec<dhruva_plugin_protocol::ChartButton>,
    opened: Vec<String>,
    notices: Vec<Stamped<Notice>>,
    drafts: Vec<PublishedDraft>,
    logs: Vec<dhruva_plugin_protocol::LogLine>,
    progress: Vec<(u64, Option<f32>, String)>,
    faults: Vec<(FaultKind, String)>,
    unrecorded: Vec<String>,
    problems: Vec<String>,
    warnings: Vec<String>,
}

struct Shared {
    plugin: PluginId,
    permissions: Vec<Permission>,
    clock: FakeClock,
    world: Mutex<World>,
    published: Mutex<Published>,
    replies: RecordedReplies,
    /// The plugin's data folder; none when its quota is 0.
    folder: Option<KitFolder>,
    picked: Mutex<PickedFiles>,
    /// `jobs.start`: what the plugin is doing, and the job it started.
    jobs: Mutex<JobRules>,
    /// `forecasts`: asks, answers and the press rule.
    forecasts: Mutex<ForecastRules>,
    /// The jobs a panel press started, run after their `on-ui` call.
    started: Mutex<Vec<StartedJob>>,
    /// Presses waiting for `jobs.wait`.
    during_job: Mutex<VecDeque<PanelPress>>,
    /// Cancel this job once `jobs.wait` has no press left to take.
    cancel_after: Mutex<Option<u64>>,
    /// The fakes the host calls; `fields.show` comes over the wire to them.
    services: Arc<Services>,
}

/// A job that `jobs.start` started from a panel press, and how it ended.
#[derive(Debug, Clone, PartialEq)]
pub struct StartedJob {
    /// The id the engine (the kit) gave the job; the plugin got the same.
    pub job: u64,
    pub name: String,
    pub args: Vec<(String, Value)>,
    /// What `run-job` returned, or why it did not.
    pub result: Result<Value, CallError>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Puts `node` in the place of the node with the same id. (The tree is at
/// most 16 levels deep, so recursion is safe.)
fn replace_node(root: &mut UiNode, node: UiNode) -> bool {
    if root.id == node.id {
        *root = node;
        return true;
    }
    match root.children.iter().position(|c| contains_id(c, &node.id)) {
        Some(i) => replace_node(&mut root.children[i], node),
        None => false,
    }
}

fn contains_id(n: &UiNode, id: &str) -> bool {
    n.id == id || n.children.iter().any(|c| contains_id(c, id))
}

impl Shared {
    fn allowed(&self, p: Permission) -> Result<(), HostError> {
        if self.permissions.contains(&p) {
            Ok(())
        } else {
            Err(HostError::NotAllowed)
        }
    }

    /// The engine's answer to one request.
    fn answer(&self, req: Request) -> Result<Reply, HostError> {
        let done = |r: Result<(), HostError>| r.map(|()| Reply::Done);
        let reply = |r: Result<Reply, HostError>| r;
        match req {
            Request::Log(l) => {
                lock(&self.published).logs.push(l);
                done(Ok(()))
            }
            Request::SetLayer(l) => {
                let mut p = lock(&self.published);
                p.problems.extend(checks::check_layer(&l));
                *p.layer_sets.entry(l.layer.clone()).or_default() += 1;
                p.layers.insert(l.layer.clone(), l);
                done(Ok(()))
            }
            Request::LayerPart(part) => {
                let mut p = lock(&self.published);
                if part.seq == 0 {
                    p.parts
                        .insert(part.layer.clone(), (1, part.features, part.times));
                    return done(Ok(()));
                }
                match p.parts.get_mut(&part.layer) {
                    Some((next, feats, times)) if *next == part.seq => {
                        *next += 1;
                        feats.extend(part.features);
                        times.extend(part.times);
                        done(Ok(()))
                    }
                    _ => done(Err(HostError::InvalidInput(
                        "a layer part arrived out of order".into(),
                    ))),
                }
            }
            Request::LayerCommit { layer, parts } => {
                let mut p = lock(&self.published);
                match p.parts.remove(&layer) {
                    Some((n, features, times)) if n == parts => {
                        let data = dhruva_plugin_protocol::LayerData {
                            layer: layer.clone(),
                            features,
                            times,
                        };
                        p.problems.extend(checks::check_layer(&data));
                        *p.layer_sets.entry(layer.clone()).or_default() += 1;
                        p.layers.insert(layer, data);
                        done(Ok(()))
                    }
                    _ => done(Err(HostError::InvalidInput(
                        "the layer parts do not add up".into(),
                    ))),
                }
            }
            Request::RemoveLayer(l) => {
                lock(&self.published).layers.remove(&l);
                done(Ok(()))
            }
            Request::SetPanel { panel, tree } => {
                let mut p = lock(&self.published);
                p.problems.extend(checks::check_panel(&panel, &tree));
                p.warnings.extend(checks::unknown_hints(&panel, &tree));
                p.panels.insert(panel, tree);
                done(Ok(()))
            }
            Request::UpdateNode { panel, node } => {
                let mut p = lock(&self.published);
                let is_root = p.panels.get(&panel).is_some_and(|r| r.id == node.id);
                p.warnings
                    .extend(checks::unknown_hints_in(&panel, &node, is_root));
                let replaced = p
                    .panels
                    .get_mut(&panel)
                    .map(|root| replace_node(root, node));
                if replaced == Some(true) {
                    let probs = p.panels.get(&panel).map(|r| checks::check_panel(&panel, r));
                    p.problems.extend(probs.unwrap_or_default());
                    done(Ok(()))
                } else {
                    done(Err(HostError::InvalidInput(
                        "no such panel or node to update".into(),
                    )))
                }
            }
            Request::SetChartButtons(buttons) => {
                let mut p = lock(&self.published);
                if let Err(e) = checks::check_chart_buttons(&buttons) {
                    return done(Err(e));
                }
                p.buttons = buttons;
                done(Ok(()))
            }
            Request::OpenPanel(panel) => {
                if let Err(e) = lock(&self.jobs).panel(Some(&panel)) {
                    return done(Err(e));
                }
                lock(&self.published).opened.push(panel);
                done(Ok(()))
            }
            Request::ClosePanel => done(lock(&self.jobs).panel(None)),
            Request::FieldsShow(list) => done(self.services.fields.show(list)),
            Request::Notice(n) => {
                if let Err(e) = self.allowed(Permission::Notices) {
                    return done(Err(e));
                }
                let mut p = lock(&self.published);
                p.problems.extend(checks::check_notice(&n));
                p.notices.push(Stamped {
                    at_utc_ms: self.clock.utc_ms(),
                    value: n,
                });
                done(Ok(()))
            }
            Request::Propose(d) => {
                if let Err(e) = self.allowed(Permission::Propose) {
                    return reply(Err(e));
                }
                let mut p = lock(&self.published);
                p.problems.extend(checks::check_draft(&d));
                let id = format!("draft-{}", p.drafts.len() + 1);
                p.drafts.push(PublishedDraft {
                    id: id.clone(),
                    proposal: d,
                    at_utc_ms: self.clock.utc_ms(),
                });
                reply(Ok(Reply::Proposed { draft: id }))
            }
            Request::ReadFix => reply(
                self.allowed(Permission::Position)
                    .map(|()| Reply::Fix(lock(&self.world).fix)),
            ),
            Request::ReadVariation(_) => {
                reply(
                    self.allowed(Permission::Position)
                        .map(|()| Reply::Variation {
                            deg_east: lock(&self.world).variation_deg,
                        }),
                )
            }
            Request::ReadRoutes => reply(
                self.allowed(Permission::RoutesRead)
                    .map(|()| lock(&self.world).read_routes()),
            ),
            Request::ReadRoute(id) => reply(
                self.allowed(Permission::RoutesRead)
                    .map(|()| lock(&self.world).read_route(&id)),
            ),
            Request::ReadMarksInBox {
                south_deg,
                west_deg,
                north_deg,
                east_deg,
                max,
            } => reply(self.allowed(Permission::RoutesRead).map(|()| {
                lock(&self.world).read_marks_in_box(south_deg, west_deg, north_deg, east_deg, max)
            })),
            Request::ReadMark(id) => reply(
                self.allowed(Permission::RoutesRead)
                    .map(|()| lock(&self.world).read_mark(&id)),
            ),
            Request::ReadTracks { page, page_size } => reply(
                self.allowed(Permission::RoutesRead)
                    .map(|()| lock(&self.world).read_tracks(page, page_size)),
            ),
            Request::ReadTrack {
                id,
                from_utc_ms,
                to_utc_ms,
                max_points,
            } => reply(self.allowed(Permission::RoutesRead).and_then(|()| {
                lock(&self.world).read_track(&id, from_utc_ms, to_utc_ms, max_points)
            })),
            Request::ReadActive { max_points } => {
                reply(self.allowed(Permission::RoutesRead).map(|()| {
                    let see = self.permissions.contains(&Permission::Position);
                    lock(&self.world).read_active(max_points, see)
                }))
            }
            // `net.start-fetch` is answered like `fetch`, at once: the answer
            // reaches the plugin from its next `jobs.wait`.
            Request::Fetch(f) | Request::StartFetch(f) => {
                if let Err(e) = self.allowed(Permission::Network) {
                    return reply(Err(e));
                }
                let answer = self.replies.answer(&f);
                match answer {
                    Err(msg) => {
                        lock(&self.published).unrecorded.push(msg.clone());
                        reply(Err(HostError::Failed(msg)))
                    }
                    Ok(Err(e)) => reply(Err(e)),
                    Ok(Ok(Reply::Fetched {
                        status,
                        headers,
                        body,
                        ..
                    })) => match &f.to_file {
                        None => reply(Ok(Reply::Fetched {
                            status,
                            headers,
                            body,
                            file_bytes: None,
                        })),
                        Some(name) => reply(self.write_download(name, status, headers, &body)),
                    },
                    Ok(Ok(other)) => reply(Ok(other)),
                }
            }
            Request::PickFile { .. } => reply(
                self.allowed(Permission::Files)
                    .and_then(|()| lock(&self.picked).pick()),
            ),
            Request::Storage(op) => match &self.folder {
                Some(f) => reply(f.serve(op)),
                None => reply(Err(HostError::NotAllowed)),
            },
            Request::PickedRead { pick, offset, len } => reply(
                self.allowed(Permission::Files)
                    .and_then(|()| lock(&self.picked).read(pick, offset, len)),
            ),
            // A drop gets no answer.
            Request::PickedClose { pick } => {
                lock(&self.picked).close(pick);
                done(Ok(()))
            }
            Request::Progress {
                job,
                fraction,
                text,
            } => {
                lock(&self.published).progress.push((job, fraction, text));
                done(Ok(()))
            }
            Request::StartJob { name, args } => lock(&self.jobs).start(&name, &args),
            Request::ForecastAsk(want) => reply(
                self.allowed(Permission::FieldsRead)
                    .and_then(|()| lock(&self.forecasts).ask(want, self.clock.utc_ms())),
            ),
            Request::ForecastAnswer { ask, offers } => {
                let commands = lock(&self.jobs).commands.clone();
                reply(
                    self.allowed(Permission::RoutesRead)
                        .and_then(|()| lock(&self.forecasts).answer(ask, offers, &commands)),
                )
            }
            Request::ForecastGet { ask, offer } => {
                let pressed = lock(&self.jobs).doing == Doing::Ui;
                reply(
                    self.allowed(Permission::FieldsRead)
                        .and_then(|()| lock(&self.forecasts).get(ask, offer, pressed)),
                )
            }
            Request::ForecastCancel { ask } => reply(lock(&self.forecasts).cancel(ask)),
            Request::NextPress { .. } => {
                let press = lock(&self.during_job).pop_front();
                lock(&self.jobs).doing = match press {
                    Some(_) => Doing::Ui,
                    None => Doing::Other,
                };
                Ok(Reply::Press(press))
            }
            // `fields` and `chart-query` are answered by the kit's fakes
            // inside the host (it never sends these); a request that comes
            // anyway is told so.
            Request::FieldPart(_)
            | Request::FieldCommit { .. }
            | Request::FieldAbort { .. }
            | Request::FieldsList
            | Request::ChartCheck { .. }
            | Request::ChartMask { .. }
            | Request::ChartSafetyDepth
            | Request::FieldsRead { .. }
            | Request::FieldsSample { .. }
            | Request::FieldRemove(_)
            | Request::FieldRemoveDataset(_) => reply(Err(HostError::Unavailable(
                "fields and charts are answered by the kit's fakes".into(),
            ))),
        }
    }

    fn write_download(
        &self,
        name: &str,
        status: u16,
        headers: Vec<(String, String)>,
        body: &[u8],
    ) -> Result<Reply, HostError> {
        let Some(folder) = &self.folder else {
            return Err(HostError::Failed("the plugin has no data folder".into()));
        };
        // As the engine: the name and the folder are checked first, then a
        // reply that is not 2xx keeps no body and writes no file.
        folder.precheck_download(name)?;
        if !(200..300).contains(&status) {
            return Ok(Reply::Fetched {
                status,
                headers,
                body: Vec::new(),
                file_bytes: None,
            });
        }
        folder.write_whole(name, body)?;
        Ok(Reply::Fetched {
            status,
            headers,
            body: Vec::new(),
            file_bytes: Some(body.len() as u64),
        })
    }
}

enum Ev {
    Loaded(Offers),
    LoadFailed(String),
    Done(CallId, Result<CallOutput, String>),
}

/// Builds a [`Kit`]: the plugin, what it may do, and what the fakes hold.
pub struct KitBuilder {
    wasm: Vec<u8>,
    plugin_id: String,
    settings_json: String,
    permissions: Vec<Permission>,
    limits: Limits,
    clock: FakeClock,
    world: World,
    charts: Result<ChartSet, String>,
    replies: Result<RecordedReplies, String>,
    data_dir: Option<PathBuf>,
    storage_bytes: Option<u64>,
    picked: PickedFiles,
    workers: usize,
    call_timeout: Duration,
}

impl KitBuilder {
    pub fn new(wasm: Vec<u8>) -> KitBuilder {
        KitBuilder {
            wasm,
            plugin_id: "org.example.under-test".to_string(),
            settings_json: "{}".to_string(),
            permissions: Vec::new(),
            limits: Limits {
                memory_bytes: 128 << 20,
                init_ms: 5000,
                quick_ms: 2000,
                storage_bytes: 0,
            },
            clock: FakeClock::new(),
            world: World::default(),
            charts: Ok(ChartSet::empty()),
            replies: Ok(RecordedReplies::none()),
            data_dir: None,
            storage_bytes: None,
            picked: PickedFiles::default(),
            workers: 3,
            call_timeout: Duration::from_secs(120),
        }
    }

    pub fn plugin_id(mut self, id: &str) -> KitBuilder {
        self.plugin_id = id.to_string();
        self
    }

    /// The permissions the user granted. None by default, so a plugin that
    /// forgets to ask for one fails here as it would for a user.
    pub fn permissions(mut self, p: &[Permission]) -> KitBuilder {
        self.permissions = p.to_vec();
        self
    }

    pub fn settings_json(mut self, json: &str) -> KitBuilder {
        self.settings_json = json.to_string();
        self
    }

    /// Memory cap, bytes (default 128 MiB).
    pub fn memory_bytes(mut self, n: u64) -> KitBuilder {
        self.limits.memory_bytes = n;
        self
    }

    /// Deadlines in milliseconds: `init` and quick calls (defaults 5000 and 2000).
    pub fn deadlines_ms(mut self, init: u32, quick: u32) -> KitBuilder {
        self.limits.init_ms = init;
        self.limits.quick_ms = quick;
        self
    }

    /// The fake clock (a clone shares the time).
    pub fn clock(mut self, c: FakeClock) -> KitBuilder {
        self.clock = c;
        self
    }

    /// The boat's latest fix.
    pub fn fix(mut self, lat_deg: f64, lon_deg: f64) -> KitBuilder {
        let at = self.clock.utc_ms();
        self.world.fix = Some(FixData {
            at: LatLon { lat_deg, lon_deg },
            cog_deg: None,
            sog_kn: None,
            accuracy_m: Some(5.0),
            utc_ms: at,
            simulated: false,
        });
        self
    }

    pub fn fix_data(mut self, f: FixData) -> KitBuilder {
        self.world.fix = Some(f);
        self
    }

    /// Magnetic variation, degrees, east positive.
    pub fn variation_deg(mut self, v: f64) -> KitBuilder {
        self.world.variation_deg = v;
        self
    }

    pub fn route(mut self, id: &str, name: &str, points: &[(f64, f64)]) -> KitBuilder {
        self.world.routes.push((
            id.to_string(),
            dhruva_plugin_protocol::RouteData {
                name: name.to_string(),
                points: points
                    .iter()
                    .map(|&(lat_deg, lon_deg)| LatLon { lat_deg, lon_deg })
                    .collect(),
            },
        ));
        self
    }

    pub fn mark(mut self, id: &str, name: &str, lat_deg: f64, lon_deg: f64) -> KitBuilder {
        self.world.marks.push(dhruva_plugin_protocol::MarkData {
            id: id.to_string(),
            name: name.to_string(),
            at: LatLon { lat_deg, lon_deg },
        });
        self
    }

    pub fn track(mut self, id: &str, name: &str, points: &[(i64, f64, f64)]) -> KitBuilder {
        self.world.tracks.push((
            id.to_string(),
            dhruva_plugin_protocol::TrackData {
                name: name.to_string(),
                points: points
                    .iter()
                    .map(|&(ms, lat_deg, lon_deg)| (ms, LatLon { lat_deg, lon_deg }))
                    .collect(),
            },
        ));
        self
    }

    /// Makes route `route_id` the active route.
    pub fn active_route(
        mut self,
        route_id: &str,
        follow: Option<dhruva_plugin_protocol::FollowStatus>,
    ) -> KitBuilder {
        self.world.active = Some((route_id.to_string(), follow));
        self
    }

    /// The fake `chart-query`, from GeoJSON text (see [`crate::chart`]).
    pub fn charts_geojson(mut self, text: &str) -> KitBuilder {
        self.charts = ChartSet::from_geojson(text);
        self
    }

    pub fn charts(mut self, c: ChartSet) -> KitBuilder {
        self.charts = Ok(c);
        self
    }

    /// Recorded network replies, from the JSON text of [`crate::replies`].
    pub fn recorded_replies(mut self, text: &str) -> KitBuilder {
        self.replies = RecordedReplies::parse(text);
        self
    }

    pub fn recorded_replies_file(mut self, path: &Path) -> KitBuilder {
        self.replies = RecordedReplies::from_file(path);
        self
    }

    /// A data folder for the plugin: this folder (made if it is not there,
    /// and left alone when the kit ends), with a quota of 64 MiB unless
    /// [`KitBuilder::storage_bytes`] says another. Files in it are the
    /// plugin's, and fetches with `to-file` write there.
    pub fn data_dir(mut self, dir: &Path) -> KitBuilder {
        self.data_dir = Some(dir.to_path_buf());
        self
    }

    /// The plugin's storage quota, in bytes (the manifest's `storage_mib`).
    /// The default is none: every `storage` call is refused, as for a plugin
    /// with `storage_mib = 0`. Without [`KitBuilder::data_dir`] the kit makes
    /// a folder in the temp folder and removes it at the end
    /// ([`Kit::data_path`] says where it is). The quota counts the bytes and
    /// 4 KiB for each file, as the engine does, and the folder holds at most
    /// 10,000 files and folders together ("no room" past either).
    pub fn storage_bytes(mut self, n: u64) -> KitBuilder {
        self.storage_bytes = Some(n);
        self
    }

    /// A file the person will pick, in memory. Each `pick-file` of the plugin
    /// takes the next one queued; when none is left the picker is cancelled.
    /// The plugin needs the `files` permission, and holds at most 4 open.
    pub fn picked_file(mut self, name: &str, bytes: Vec<u8>) -> KitBuilder {
        self.picked.queue(name, bytes);
        self
    }

    /// How long the kit waits for an answer before it gives up (a guard
    /// against a hang, default 120 s; the host's own deadlines come first).
    pub fn call_timeout(mut self, t: Duration) -> KitBuilder {
        self.call_timeout = t;
        self
    }

    /// Loads the plugin and runs its `init`.
    pub fn start(self) -> Result<Kit, KitError> {
        let charts = self
            .charts
            .map_err(|e| KitError::Setup(format!("chart file: {e}")))?;
        let replies = self
            .replies
            .map_err(|e| KitError::Setup(format!("recorded replies: {e}")))?;
        let quota = match (self.storage_bytes, &self.data_dir) {
            (Some(n), _) => n,
            (None, Some(_)) => 64 << 20,
            (None, None) => 0,
        };
        let folder = if quota == 0 {
            None
        } else {
            Some(
                match &self.data_dir {
                    Some(d) => KitFolder::at(d, quota),
                    None => KitFolder::temp(quota),
                }
                .map_err(KitError::Setup)?,
            )
        };
        let mut limits = self.limits;
        limits.storage_bytes = quota;
        let services = Services::new(&self.plugin_id, charts, &self.permissions);
        let kit_services = services.clone();
        let shared = Arc::new(Shared {
            plugin: PluginId(self.plugin_id.clone()),
            permissions: self.permissions.clone(),
            clock: self.clock.clone(),
            world: Mutex::new(self.world),
            published: Mutex::new(Published::default()),
            replies,
            folder,
            picked: Mutex::new(self.picked),
            jobs: Mutex::new(JobRules::default()),
            forecasts: Mutex::new(ForecastRules::default()),
            started: Mutex::new(Vec::new()),
            during_job: Mutex::new(VecDeque::new()),
            cancel_after: Mutex::new(None),
            services: services.clone(),
        });
        let (engine_end, host_end) =
            UnixStream::pair().map_err(|e| KitError::Setup(format!("socket pair: {e}")))?;
        let cfg = HostConfig {
            workers: self.workers,
            unstable: Some(Unstable(services)),
            ..HostConfig::default()
        };
        let (done_tx, done_rx) = channel();
        let host = std::thread::spawn(move || {
            let r = run(host_end, cfg);
            let _ = done_tx.send(r);
        });
        let write = Arc::new(Mutex::new(
            engine_end
                .try_clone()
                .map_err(|e| KitError::Setup(format!("socket: {e}")))?,
        ));
        let (tx, rx) = channel::<Ev>();
        let reader = {
            let sock = engine_end
                .try_clone()
                .map_err(|e| KitError::Setup(format!("socket: {e}")))?;
            let (shared, write) = (shared.clone(), write.clone());
            std::thread::spawn(move || reader_loop(sock, shared, write, tx))
        };
        let mut kit = Kit {
            shared,
            write,
            sock: engine_end,
            rx,
            host: Some(host),
            reader: Some(reader),
            done_rx,
            next_call: 1,
            offers: Offers {
                layers: vec![],
                panels: vec![],
                commands: vec![],
                settings_schema: None,
                wants: vec![],
            },
            call_timeout: self.call_timeout,
            services: kit_services,
        };
        kit.load(&self.wasm, limits, &self.settings_json)?;
        Ok(kit)
    }
}

fn reader_loop(
    mut sock: UnixStream,
    shared: Arc<Shared>,
    write: Arc<Mutex<UnixStream>>,
    tx: Sender<Ev>,
) {
    while let Ok(m) = read_frame::<_, FromHost>(&mut sock) {
        match m {
            FromHost::Request { req, request, .. } => {
                let result = shared.answer(request);
                if matches!(req.0, 0) {
                    // A message that is not waited for (a closed picked
                    // file) gets no answer.
                    continue;
                }
                // No press left for a job that is to be cancelled then.
                let cancel = matches!(result, Ok(Reply::Press(None)))
                    .then(|| lock(&shared.cancel_after).take())
                    .flatten();
                let msg = ToHost::Reply { req, result };
                let g = lock(&write);
                let _ = write_frame(&mut &*g, &msg);
                if let Some(job) = cancel {
                    let plugin = shared.plugin.clone();
                    let _ = write_frame(&mut &*g, &ToHost::Cancel { plugin, job });
                }
            }
            FromHost::Loaded { offers, .. } => {
                {
                    let mut j = lock(&shared.jobs);
                    j.commands = offers.commands.clone();
                    j.panels = offers.panels.iter().map(|p| p.id.clone()).collect();
                    j.doing = Doing::Idle;
                }
                let _ = tx.send(Ev::Loaded(offers));
            }
            FromHost::LoadFailed { text, .. } => {
                let _ = tx.send(Ev::LoadFailed(text));
            }
            FromHost::CallDone { id, result } => {
                let _ = tx.send(Ev::Done(id, result));
            }
            FromHost::Fault { kind, text, .. } => {
                lock(&shared.published).faults.push((kind, text));
            }
            FromHost::Hello { .. } | FromHost::Pong { .. } => {}
        }
    }
}

/// A plugin running in-process with the fakes around it.
pub struct Kit {
    shared: Arc<Shared>,
    write: Arc<Mutex<UnixStream>>,
    sock: UnixStream,
    rx: Receiver<Ev>,
    host: Option<JoinHandle<()>>,
    reader: Option<JoinHandle<()>>,
    done_rx: Receiver<Result<(), dhruva_plugin_host::HostExit>>,
    next_call: u64,
    offers: Offers,
    call_timeout: Duration,
    services: Arc<Services>,
}

impl Kit {
    pub fn builder(wasm: Vec<u8>) -> KitBuilder {
        KitBuilder::new(wasm)
    }

    /// Reads a built component, for [`Kit::builder`].
    pub fn read_wasm(path: &Path) -> Result<Vec<u8>, KitError> {
        std::fs::read(path)
            .map_err(|e| KitError::Setup(format!("cannot read {}: {e}", path.display())))
    }

    fn load(&mut self, wasm: &[u8], limits: Limits, settings_json: &str) -> Result<(), KitError> {
        let msg = ToHost::Load {
            plugin: self.shared.plugin.clone(),
            wasm: wasm.to_vec(),
            compiled: None,
            limits,
            first_run: true,
            settings_json: settings_json.to_string(),
            permissions: self.shared.permissions.clone(),
        };
        {
            let g = lock(&self.write);
            write_frame(&mut &*g, &msg).map_err(|_| KitError::HostGone)?;
        }
        match self.rx.recv_timeout(self.call_timeout) {
            Ok(Ev::Loaded(o)) => {
                self.offers = o;
                Ok(())
            }
            Ok(Ev::LoadFailed(text)) => Err(KitError::LoadFailed {
                text,
                fault: lock(&self.shared.published).faults.last().cloned(),
            }),
            Ok(Ev::Done(..)) => Err(KitError::HostGone),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(KitError::TimedOut),
            Err(_) => Err(KitError::HostGone),
        }
    }

    fn call(&mut self, call: Call) -> Result<CallOutput, CallError> {
        let r = self.call_running(call);
        lock(&self.shared.jobs).doing = Doing::Idle;
        r
    }

    fn call_running(&mut self, call: Call) -> Result<CallOutput, CallError> {
        let id = CallId(self.next_call);
        self.next_call += 1;
        let faults_before = lock(&self.shared.published).faults.len();
        lock(&self.shared.jobs).doing = match call {
            Call::Ui { .. } => Doing::Ui,
            _ => Doing::Other,
        };
        {
            let mut g = lock(&self.write);
            write_frame(
                &mut *g,
                &ToHost::Call {
                    id,
                    plugin: self.shared.plugin.clone(),
                    call,
                },
            )
            .map_err(|_| CallError::HostGone)?;
        }
        loop {
            match self.rx.recv_timeout(self.call_timeout) {
                Ok(Ev::Done(got, result)) if got == id => {
                    let fault = lock(&self.shared.published)
                        .faults
                        .get(faults_before..)
                        .and_then(|f| f.first().cloned());
                    return match (fault, result) {
                        (Some((kind, text)), _) => Err(CallError::Fault { kind, text }),
                        (None, Ok(o)) => Ok(o),
                        (None, Err(t)) => Err(CallError::Failed(t)),
                    };
                }
                // An answer to an earlier call that timed out.
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Err(CallError::TimedOut),
                Err(_) => return Err(CallError::HostGone),
            }
        }
    }

    // ---------------------------------------------------------- calls

    /// The plugin's data folder on disk, if it has a quota (see
    /// [`KitBuilder::storage_bytes`]). A test may read what the plugin wrote,
    /// or put files there before the plugin asks for them.
    pub fn data_path(&self) -> Option<&Path> {
        self.shared.folder.as_ref().map(|f| f.path())
    }

    /// What the plugin returned from `init`.
    pub fn offers(&self) -> &Offers {
        &self.offers
    }

    /// Runs a command. The plugin must offer it (as the engine requires).
    pub fn command(&mut self, name: &str, args: &[(&str, Value)]) -> Result<Value, CallError> {
        if !self.offers.commands.iter().any(|c| c.name == name) {
            return Err(CallError::NoSuchCommand(name.to_string()));
        }
        let args = args
            .iter()
            .map(|(n, v)| (n.to_string(), v.clone()))
            .collect();
        match self.call(Call::Command {
            name: name.to_string(),
            args,
        })? {
            CallOutput::Value(v) => Ok(v),
            CallOutput::Done => Err(CallError::Failed("the command gave no value".into())),
        }
    }

    /// Runs a job (no deadline; the guard time of the kit applies). Cancel
    /// from another thread with [`Kit::cancel_job`] is not possible here: a
    /// job that never ends ends with [`CallError::TimedOut`].
    pub fn job(
        &mut self,
        job: u64,
        name: &str,
        args: &[(&str, Value)],
    ) -> Result<Value, CallError> {
        let args = args
            .iter()
            .map(|(n, v)| (n.to_string(), v.clone()))
            .collect();
        match self.call(Call::Job {
            job,
            name: name.to_string(),
            args,
        })? {
            CallOutput::Value(v) => Ok(v),
            CallOutput::Done => Err(CallError::Failed("the job gave no value".into())),
        }
    }

    /// Tells the host to cancel a job (the plugin sees `is-cancelled`).
    pub fn cancel_job(&self, job: u64) {
        let mut g = lock(&self.write);
        let _ = write_frame(
            &mut *g,
            &ToHost::Cancel {
                plugin: self.shared.plugin.clone(),
                job,
            },
        );
    }

    /// Delivers an event as is.
    pub fn event(&mut self, e: Event) -> Result<(), CallError> {
        self.call(Call::Event(e)).map(|_| ())
    }

    /// Delivers a chart-time or field event to the guest's `time-guest`
    /// export, as the engine does. The kit sends it whatever the plugin
    /// `want`s. A guest without the export gets `Err(CallError::Failed(..))`
    /// whose text names `time-guest`; nothing panics.
    pub fn time_event(&mut self, e: dhruva_plugin_protocol::TimeEvent) -> Result<(), CallError> {
        self.call(Call::TimeEvent(e)).map(|_| ())
    }

    // ---------------------------------------------------- forecasts

    /// Delivers a forecast event to the guest's `forecast-guest` export, as
    /// the engine does. Offers sent for the plugin's live ask can then be
    /// got from a press ([`Kit::ui`]); `done`, `stopped` and `failed` end
    /// the job of that `get`.
    pub fn forecast_event(&mut self, e: ForecastEvent) -> Result<(), CallError> {
        lock(&self.shared.forecasts).told(&e);
        self.call(Call::ForecastEvent(e)).map(|_| ())
    }

    /// The offers for the plugin's live ask, as the engine sends them when
    /// every supplier answered.
    pub fn forecast_offers(
        &mut self,
        metered: bool,
        offers: &[ForecastOffered],
    ) -> Result<(), CallError> {
        self.forecast_offers_unanswered(metered, 0, offers)
    }

    /// [`Kit::forecast_offers`] when `unanswered` suppliers did not answer
    /// in time.
    pub fn forecast_offers_unanswered(
        &mut self,
        metered: bool,
        unanswered: u32,
        offers: &[ForecastOffered],
    ) -> Result<(), CallError> {
        let ask = lock(&self.shared.forecasts)
            .live()
            .ok_or_else(|| CallError::Failed("the plugin has not asked".into()))?;
        self.forecast_event(ForecastEvent::Offers {
            ask,
            metered,
            unanswered,
            offers: offers.to_vec(),
        })
    }

    /// Asks the plugin, as a supplier, for a forecast, and gives what it
    /// answered while it handled that (`None`: nothing). The kit does not
    /// check that it wants `forecast-asked`. The app asks only a plugin with
    /// `routes-read`, so without that permission this is an error.
    pub fn ask_forecast(
        &mut self,
        want: ForecastWant,
    ) -> Result<Option<Vec<ForecastOffer>>, CallError> {
        if !self.shared.permissions.contains(&Permission::RoutesRead) {
            return Err(CallError::Failed(
                "the app would not ask this plugin: it has no routes-read permission".into(),
            ));
        }
        check_forecast_want(&want).map_err(CallError::Failed)?;
        let ask = lock(&self.shared.forecasts).put_to_it();
        self.call(Call::ForecastEvent(ForecastEvent::Asked { ask, want }))?;
        Ok(lock(&self.shared.forecasts).answers.get(&ask).cloned())
    }

    /// The forecasts the plugin asked for: each ask's number and want.
    pub fn forecast_asks(&self) -> Vec<(u64, ForecastWant)> {
        lock(&self.shared.forecasts).asks.clone()
    }

    /// The offers the plugin got with `forecasts.get`: ask and offer id.
    pub fn forecast_gets(&self) -> Vec<(u64, String)> {
        lock(&self.shared.forecasts).gets.clone()
    }

    /// The asks the plugin cancelled.
    pub fn forecast_cancels(&self) -> Vec<u64> {
        lock(&self.shared.forecasts).cancels.clone()
    }

    /// The person moved the time bar to `utc_ms`.
    pub fn chart_time_changed(&mut self, utc_ms: i64) -> Result<(), CallError> {
        self.time_event(dhruva_plugin_protocol::TimeEvent::ChartTimeChanged(utc_ms))
    }

    /// The person went back to "now".
    pub fn chart_time_now(&mut self) -> Result<(), CallError> {
        self.time_event(dhruva_plugin_protocol::TimeEvent::ChartTimeNow)
    }

    /// A field this plugin read was dropped.
    pub fn field_dropped(&mut self, id: &str) -> Result<(), CallError> {
        self.time_event(dhruva_plugin_protocol::TimeEvent::FieldDropped(id.into()))
    }

    /// A field this plugin read was replaced by new data.
    pub fn field_replaced(&mut self, id: &str) -> Result<(), CallError> {
        self.time_event(dhruva_plugin_protocol::TimeEvent::FieldReplaced(id.into()))
    }

    /// Another plugin published, replaced or removed a field. The app sends
    /// this only to a plugin with the `fields-read` permission.
    pub fn fields_changed(&mut self) -> Result<(), CallError> {
        self.time_event(dhruva_plugin_protocol::TimeEvent::FieldsChanged)
    }

    /// A press, a toggle, a typed value in one of the plugin's panels. If
    /// the plugin starts a job with `jobs.start` while it handles it, the
    /// job runs when this call has returned, as it does in the app, and ends
    /// before this returns (a job that never ends ends with
    /// [`CallError::TimedOut`]). What it did is in [`Kit::started_jobs`]; a
    /// failed job is not an error of `ui`.
    pub fn ui(&mut self, panel: &str, node: &str, action: UiAction) -> Result<(), CallError> {
        let r = self.call(Call::Ui {
            panel: panel.to_string(),
            node: node.to_string(),
            action,
        });
        let pending = lock(&self.shared.jobs).pending.take();
        // A call that faulted starts nothing.
        let (Ok(_), Some(p)) = (&r, pending) else {
            return r.map(|_| ());
        };
        let result = self
            .call(Call::Job {
                job: p.job,
                name: p.name.clone(),
                args: p.args.clone(),
            })
            .and_then(|o| match o {
                CallOutput::Value(v) => Ok(v),
                CallOutput::Done => Err(CallError::Failed("the job gave no value".into())),
            });
        lock(&self.shared.started).push(StartedJob {
            job: p.job,
            name: p.name,
            args: p.args,
            result,
        });
        Ok(())
    }

    /// A person pressed the plugin's button on a tapped place (`name`: the
    /// mark's, if they tapped one): `on-ui("chart-place", <command>,
    /// set-position)`, with everything [`Kit::ui`] does. As in the app, only
    /// the first two commands that take a position and are not jobs have a
    /// button.
    pub fn press_place(
        &mut self,
        command: &str,
        at: LatLon,
        name: Option<&str>,
    ) -> Result<(), CallError> {
        let has_button = self
            .offers
            .commands
            .iter()
            .filter(|c| c.takes_position && !c.is_job)
            .take(2)
            .any(|c| c.name == command);
        if !has_button {
            return Err(CallError::NoSuchCommand(command.to_string()));
        }
        check_position(&at, "that position").map_err(CallError::Failed)?;
        if name.is_some_and(|n| n.chars().count() > MAX_LABEL_CHARS) {
            return Err(CallError::Failed("that name is too long".into()));
        }
        let place = PickedPlace {
            at,
            name: name.map(str::to_string),
        };
        self.ui(PLACE_PANEL, command, UiAction::SetPosition(place))
    }

    /// The jobs the plugin started with `jobs.start` while it handled a
    /// press ([`Kit::ui`]), in order, with how each ended.
    pub fn started_jobs(&self) -> Vec<StartedJob> {
        lock(&self.shared.started).clone()
    }

    /// A new fix: the fake `nav` now answers with it, stamped with the fake
    /// clock, and the plugin gets a `fix` event if its offers `want` it (the
    /// engine sends only the events a plugin wants).
    pub fn push_fix(&mut self, lat_deg: f64, lon_deg: f64) -> Result<(), CallError> {
        let fix = FixData {
            at: LatLon { lat_deg, lon_deg },
            cog_deg: None,
            sog_kn: None,
            accuracy_m: Some(5.0),
            utc_ms: self.shared.clock.utc_ms(),
            simulated: false,
        };
        lock(&self.shared.world).fix = Some(fix);
        if self.offers.wants.contains(&EventKind::Fix) {
            self.event(Event::Fix(fix))
        } else {
            Ok(())
        }
    }

    /// New settings: the host's `settings.get` follows, and the plugin gets
    /// `settings-changed` (the engine sends it to every plugin).
    pub fn set_settings_json(&mut self, json: &str) -> Result<(), CallError> {
        self.event(Event::SettingsChanged {
            settings_json: json.to_string(),
        })
    }

    /// The person said yes (or no) to a draft the plugin proposed.
    pub fn approve_draft(&mut self, id: &str) -> Result<(), CallError> {
        self.draft_result(id, true)
    }

    pub fn reject_draft(&mut self, id: &str) -> Result<(), CallError> {
        self.draft_result(id, false)
    }

    fn draft_result(&mut self, id: &str, approved: bool) -> Result<(), CallError> {
        if self.offers.wants.contains(&EventKind::DraftResult) {
            self.event(Event::DraftResult {
                draft: id.to_string(),
                approved,
            })
        } else {
            Ok(())
        }
    }

    // ---------------------------------------------------------- what the plugin published

    pub fn clock(&self) -> FakeClock {
        self.shared.clock.clone()
    }

    /// Changes what the fake `nav`, `routes` and marks hold.
    pub fn with_world<R>(&self, f: impl FnOnce(&mut World) -> R) -> R {
        f(&mut lock(&self.shared.world))
    }

    /// The layer a plugin published under this id, as the app would draw it.
    pub fn layer(&self, id: &str) -> Option<dhruva_plugin_protocol::LayerData> {
        lock(&self.shared.published).layers.get(id).cloned()
    }

    /// How many times the plugin replaced that layer.
    pub fn layer_replacements(&self, id: &str) -> u32 {
        lock(&self.shared.published)
            .layer_sets
            .get(id)
            .copied()
            .unwrap_or(0)
    }

    pub fn panel(&self, id: &str) -> Option<UiNode> {
        lock(&self.shared.published).panels.get(id).cloned()
    }

    /// The buttons the plugin has on the chart now.
    pub fn chart_buttons(&self) -> Vec<dhruva_plugin_protocol::ChartButton> {
        lock(&self.shared.published).buttons.clone()
    }

    /// Every panel the plugin asked the app to open, in order.
    pub fn opened_panels(&self) -> Vec<String> {
        lock(&self.shared.published).opened.clone()
    }

    pub fn notices(&self) -> Vec<Stamped<Notice>> {
        lock(&self.shared.published).notices.clone()
    }

    pub fn drafts(&self) -> Vec<PublishedDraft> {
        lock(&self.shared.published).drafts.clone()
    }

    pub fn logs(&self) -> Vec<dhruva_plugin_protocol::LogLine> {
        lock(&self.shared.published).logs.clone()
    }

    /// `(job, fraction, text)` of every `jobs.progress`.
    pub fn progress(&self) -> Vec<(u64, Option<f32>, String)> {
        lock(&self.shared.published).progress.clone()
    }

    /// Every fault the host reported.
    pub fn faults(&self) -> Vec<(FaultKind, String)> {
        lock(&self.shared.published).faults.clone()
    }

    /// The fetches no recorded reply matched, each as the message the plugin
    /// got: `no recorded reply for GET https://…`.
    pub fn unrecorded_fetches(&self) -> Vec<String> {
        lock(&self.shared.published).unrecorded.clone()
    }

    /// What the checks of [`crate::checks`] found in everything published so
    /// far (empty is a pass).
    pub fn problems(&self) -> Vec<String> {
        lock(&self.shared.published).problems.clone()
    }

    /// Every field the plugin published, in the order it first published
    /// them: the identity (dataset, quantity, level, part), the meta (source,
    /// run time, valid times), the grid shapes and the number of values.
    /// A field the plugin replaced shows its new data with `replaced` set; a
    /// field it removed stays in the list with `removed` set.
    pub fn published_fields(&self) -> Vec<crate::PublishedField> {
        self.services.fields.published()
    }

    /// A press that happens while the next job runs: its `jobs.wait` (or
    /// `jobs::fetch`) takes it, the oldest first.
    pub fn press_during_job(&mut self, panel: &str, node: &str, action: UiAction) {
        lock(&self.shared.during_job).push_back(PanelPress {
            panel: panel.into(),
            node: node.into(),
            action,
        });
    }

    /// Cancels `job` once it has taken every press from
    /// [`Kit::press_during_job`], so a job that waits for ever ends.
    pub fn cancel_after_presses(&mut self, job: u64) {
        *lock(&self.shared.cancel_after) = Some(job);
    }

    /// The fields the plugin asked to have drawn, and how.
    pub fn shown_fields(&self) -> Vec<(String, dhruva_plugin_protocol::LookName)> {
        self.services.fields.shown()
    }

    /// Things that are allowed but may be a slip: today, display hints the
    /// app does not know.
    pub fn warnings(&self) -> Vec<String> {
        lock(&self.shared.published).warnings.clone()
    }
}

impl Drop for Kit {
    fn drop(&mut self) {
        {
            let mut g = lock(&self.write);
            let _ = write_frame(&mut *g, &ToHost::Shutdown);
        }
        let _ = self.sock.shutdown(std::net::Shutdown::Both);
        // Wait a little for the host; a plugin stuck in host code must not
        // hang a test, so after that the thread is left to end by itself.
        if self.done_rx.recv_timeout(Duration::from_secs(10)).is_ok() {
            if let Some(h) = self.host.take() {
                let _ = h.join();
            }
            if let Some(r) = self.reader.take() {
                let _ = r.join();
            }
        }
    }
}
