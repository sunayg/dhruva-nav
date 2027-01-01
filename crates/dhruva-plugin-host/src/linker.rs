// SPDX-License-Identifier: Apache-2.0 OR MIT
//! What a plugin may call. Each host import is either answered here
//! (`settings.get`, `jobs.is-cancelled`) or becomes a `FromHost::Request`
//! that the calling worker waits on, bounded by the call's own deadline.

use crate::caps;
use crate::store::{Answer, PERSON_WAIT_MAX, PickedFile, PluginState};
use dhruva_plugin_protocol::{self as p, FromHost};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;
use wasmtime::StoreContextMut;
use wasmtime::component::{HasSelf, Linker, Resource};
use wasmtime_wasi::p2::DynPollable;
use wasmtime_wasi_io::bindings::wasi::io::poll::HostPollable;

pub mod bindings {
    wasmtime::component::bindgen!({
        path: "../dhruva-plugin-api/wit",
        world: "plugin",
        imports: { default: trappable },
        with: {
            "dhruva:plugin/files.picked-file": crate::store::PickedFile,
        },
    });
}

use bindings::dhruva::plugin::{
    chart_query, drafts, fields, files, forecasts, jobs, layers, log, nav, net, notices,
    route_drafts, routes, settings, storage, timed_layers, types as w, ui,
};

/// The API version told to a plugin in `init-context`.
pub const API_VERSION: &str = "0.2.0";

/// How often a worker waiting for the engine looks at its deadline.
const WAIT_POLL: Duration = Duration::from_millis(50);

/// The linker for every plugin: WASI 0.2 without network, env, args, stdin
/// or any folder, and the Dhruva interfaces.
pub fn build_linker(engine: &wasmtime::Engine) -> wasmtime::Result<Linker<PluginState>> {
    let mut linker = Linker::new(engine);
    // WASI 0.2, with what a plugin may not do switched off in its context
    // (`WasiCtx`: no sockets or name lookup, no env, args or stdin, and no
    // preopened folder, so `std::fs` finds nothing; see `runtime.rs`). A
    // connect attempt gets "permission denied". The plugin's files go through
    // the `storage` interface.
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
    // WASI's own `poll` and `block` wait inside host code, where neither the
    // epoch deadline nor an unload can reach them. Ours wait in slices and
    // look at the deadline between slices.
    linker.allow_shadowing(true);
    let mut poll = linker.instance("wasi:io/poll@0.2.12")?;
    poll.func_wrap(
        "poll",
        |mut cx: StoreContextMut<'_, PluginState>,
         (list,): (Vec<Resource<DynPollable>>,)|
         -> wasmtime::Result<(Vec<u32>,)> {
            if list.is_empty() {
                return Err(wasmtime::format_err!("empty poll list"));
            }
            Ok((wait_ready(&mut cx, &list)?,))
        },
    )?;
    poll.func_wrap(
        "[method]pollable.block",
        |mut cx: StoreContextMut<'_, PluginState>,
         (one,): (Resource<DynPollable>,)|
         -> wasmtime::Result<()> {
            wait_ready(&mut cx, &[one])?;
            Ok(())
        },
    )?;
    linker.allow_shadowing(false);
    bindings::Plugin::add_to_linker::<PluginState, HasSelf<PluginState>>(&mut linker, |s| s)?;
    Ok(linker)
}

/// How often a waiting plugin looks at its pollables, and at its deadline.
const POLL_SLICE: Duration = Duration::from_millis(5);

/// The indexes of the ready pollables, waiting for at least one in slices.
/// Ends with a trap when the call must stop (deadline, unload, shutdown).
fn wait_ready(
    cx: &mut StoreContextMut<'_, PluginState>,
    list: &[Resource<DynPollable>],
) -> wasmtime::Result<Vec<u32>> {
    let mut last = std::time::Instant::now();
    loop {
        // A long gap since the last look: the process was frozen, and the
        // ticker is crediting that time. Let it before judging the deadline.
        if last.elapsed() < crate::store::FROZEN_GAP {
            cx.data().check_alive()?;
        }
        last = std::time::Instant::now();
        let mut ready = Vec::new();
        for (i, p) in list.iter().enumerate() {
            let probe = Resource::<DynPollable>::new_borrow(p.rep());
            let table = &mut cx.data_mut().table;
            if wasmtime_wasi::runtime::in_tokio(HostPollable::ready(table, probe))? {
                ready.push(u32::try_from(i)?);
            }
        }
        if !ready.is_empty() {
            return Ok(ready);
        }
        std::thread::sleep(POLL_SLICE);
    }
}

type Hosted<T> = wasmtime::Result<Result<T, w::HostError>>;

/// The longest one `jobs.wait` waits.
const MAX_WAIT_MS: u32 = 1000;
/// How often a wait asks the engine for a press.
const PRESS_POLL: Duration = Duration::from_millis(100);
/// Fetches a job may have started and not yet been given.
const MAX_STARTED_FETCHES: usize = 4;

/// A fetch the job started: the number the plugin has for it, the request,
/// and where its answer arrives.
pub(crate) struct StartedFetch {
    number: u64,
    pub req: p::ReqId,
    rx: Receiver<Answer>,
}

fn mismatch() -> w::HostError {
    w::HostError::Failed("the engine sent a reply that does not fit the request".into())
}

impl PluginState {
    /// A panel the host refused before sending it: the plugin gets the
    /// error, and one line in the log under its name (at most one in ten
    /// seconds). No strike, and the host goes on.
    fn refused_panel(&mut self, panel: &str, e: p::HostError) -> w::HostError {
        if self.shared.refusals.due(self.host.clock.now()) {
            eprintln!(
                "dhruva-plugin-host: plugin {}: panel \"{}\" refused: {}",
                self.shared.id.0,
                caps::clean_text(panel, 64),
                match &e {
                    p::HostError::InvalidInput(t) => caps::clean_text(t, 200),
                    p::HostError::TooLarge => "too large".to_string(),
                    _ => "not accepted".to_string(),
                }
            );
        }
        e.into()
    }

    /// Send a request to the engine: its id and where the answer will
    /// arrive.
    fn send_request(
        &mut self,
        mut req: p::Request,
    ) -> wasmtime::Result<Result<(p::ReqId, Receiver<Answer>), p::HostError>> {
        if let Err(e) = caps::check_request(&mut req) {
            return Ok(Err(e));
        }
        self.check_alive()?;
        let (id, rx) = self.host.register();
        let msg = FromHost::Request {
            plugin: self.shared.id.clone(),
            req: id,
            request: req,
        };
        // A full outbox (an engine that does not read) holds the caller only
        // as long as its call may run.
        let sent = match self.host.out.send_while(msg, || self.check_alive()) {
            Ok(sent) => sent,
            Err(e) => {
                self.host.forget(id);
                return Err(e);
            }
        };
        if !sent {
            self.host.forget(id);
            return Err(wasmtime::Trap::Interrupt.into());
        }
        Ok(Ok((id, rx)))
    }

    /// The first started fetch whose answer is here.
    fn fetch_answered(&mut self) -> wasmtime::Result<Option<w::Wake>> {
        for i in 0..self.fetches.len() {
            let result = match self.fetches[i].rx.try_recv() {
                Ok(Answer { result }) => result,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => {
                    self.check_alive()?;
                    return Err(wasmtime::Trap::Interrupt.into());
                }
            };
            let number = self.fetches.remove(i).number;
            let result = match result {
                Ok(reply) => fetched(reply).ok_or_else(mismatch),
                Err(e) => Err(e.into()),
            };
            return Ok(Some(w::Wake::Fetched((number, result))));
        }
        Ok(None)
    }

    /// Send a request to the engine and wait for its reply. The outer error
    /// is a trap (deadline, cancel grace, unload or shutdown); the inner is a
    /// refusal the plugin can see.
    fn ask(&mut self, req: p::Request) -> wasmtime::Result<Result<p::Reply, p::HostError>> {
        let (id, rx) = match self.send_request(req)? {
            Ok(sent) => sent,
            Err(e) => return Ok(Err(e)),
        };
        let mut last = std::time::Instant::now();
        loop {
            let was_frozen = last.elapsed() >= crate::store::FROZEN_GAP + WAIT_POLL;
            last = std::time::Instant::now();
            match rx.recv_timeout(WAIT_POLL) {
                Ok(Answer { result }) => return Ok(result),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    // After a freeze the ticker credits the lost time first.
                    if !was_frozen && let Err(e) = self.check_alive() {
                        self.host.forget(id);
                        return Err(e);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    self.host.forget(id);
                    self.check_alive()?;
                    return Err(wasmtime::Trap::Interrupt.into());
                }
            }
        }
    }

    /// `ask` for a wait that is the person's: the time spent here does not
    /// count against the call's deadline (spec §6.3). The call's deadline
    /// and the watchdog's are moved on by the time waited, and while it
    /// waits the call is held only to [`PERSON_WAIT_MAX`], the unload and the
    /// shutdown. A job has no deadline and keeps none.
    fn ask_person(&mut self, req: p::Request) -> wasmtime::Result<Result<p::Reply, p::HostError>> {
        let started = self.host.clock.now();
        let saved = self.call.deadline;
        if saved.is_some() {
            self.call.deadline = Some(started + PERSON_WAIT_MAX);
        }
        let exec = self.shared.pause_exec(started, PERSON_WAIT_MAX);
        let r = self.ask(req);
        let waited = self.host.clock.now().saturating_sub(started);
        // A wait that hit the cap gets no more time than it had.
        self.call.deadline = saved.map(|d| d + waited);
        self.shared.resume_exec(exec, waited);
        r
    }

    /// `ask`, then `f` on the reply; `f` gives `None` for a reply of the
    /// wrong kind.
    fn ask_with<T>(&mut self, req: p::Request, f: impl FnOnce(p::Reply) -> Option<T>) -> Hosted<T> {
        Ok(match self.ask(req)? {
            Err(e) => Err(e.into()),
            Ok(reply) => f(reply).ok_or_else(mismatch),
        })
    }

    /// For requests whose answer is "done".
    fn ask_done(&mut self, req: p::Request) -> Hosted<()> {
        self.ask_with(req, |r| matches!(r, p::Reply::Done).then_some(()))
    }
}

// ---------------------------------------------------------------- interfaces

impl w::Host for PluginState {}

impl log::Host for PluginState {
    fn log(&mut self, line: w::LogLine) -> wasmtime::Result<()> {
        if let Some(h) = &self.host.import_hook {
            (h.0)();
        }
        // A refusal of a log line is not the plugin's business.
        let _ = self.ask(p::Request::Log(line.into()))?;
        Ok(())
    }
}

impl settings::Host for PluginState {
    fn get(&mut self) -> wasmtime::Result<String> {
        Ok(self.shared.settings())
    }
}

impl nav::Host for PluginState {
    fn latest_fix(&mut self) -> Hosted<Option<w::FixData>> {
        self.ask_with(p::Request::ReadFix, |r| match r {
            p::Reply::Fix(f) => Some(f.map(Into::into)),
            _ => None,
        })
    }

    fn magnetic_variation(&mut self, at: w::LatLon) -> Hosted<f64> {
        self.ask_with(p::Request::ReadVariation(at.into()), |r| match r {
            p::Reply::Variation { deg_east } => Some(deg_east),
            _ => None,
        })
    }
}

impl routes::Host for PluginState {
    fn list_routes(&mut self) -> Hosted<Vec<w::RouteSummary>> {
        self.ask_with(p::Request::ReadRoutes, |r| match r {
            p::Reply::Routes(v) => Some(v.into_iter().map(Into::into).collect()),
            _ => None,
        })
    }

    fn read_route(&mut self, id: String) -> Hosted<Option<w::RouteData>> {
        self.ask_with(p::Request::ReadRoute(id), |r| match r {
            p::Reply::Route(v) => Some(v.map(Into::into)),
            _ => None,
        })
    }

    fn read_marks_in_box(&mut self, area: w::GeoBox, max: u16) -> Hosted<Vec<w::MarkData>> {
        let req = p::Request::ReadMarksInBox {
            south_deg: area.south_deg,
            west_deg: area.west_deg,
            north_deg: area.north_deg,
            east_deg: area.east_deg,
            max,
        };
        self.ask_with(req, |r| match r {
            p::Reply::Marks(v) => Some(v.into_iter().map(Into::into).collect()),
            _ => None,
        })
    }

    fn read_mark(&mut self, id: String) -> Hosted<Option<w::MarkData>> {
        self.ask_with(p::Request::ReadMark(id), |r| match r {
            p::Reply::Mark(v) => Some(v.map(Into::into)),
            _ => None,
        })
    }

    fn list_tracks(&mut self, page: u32, page_size: u16) -> Hosted<w::TrackPage> {
        self.ask_with(p::Request::ReadTracks { page, page_size }, |r| match r {
            p::Reply::Tracks { items, total } => Some(w::TrackPage {
                items: items.into_iter().map(Into::into).collect(),
                total,
            }),
            _ => None,
        })
    }

    fn read_track(
        &mut self,
        id: String,
        from_utc_ms: Option<i64>,
        to_utc_ms: Option<i64>,
        max_points: u32,
    ) -> Hosted<w::TrackData> {
        let req = p::Request::ReadTrack {
            id,
            from_utc_ms,
            to_utc_ms,
            max_points,
        };
        self.ask_with(req, |r| match r {
            p::Reply::Track(t) => Some(t.into()),
            _ => None,
        })
    }

    fn read_active(&mut self, max_points: u32) -> Hosted<w::ActiveState> {
        self.ask_with(p::Request::ReadActive { max_points }, |r| match r {
            p::Reply::Active {
                route,
                points,
                follow,
            } => Some(w::ActiveState {
                route: route.map(Into::into),
                points: points.into_iter().map(Into::into).collect(),
                follow: follow.map(Into::into),
            }),
            _ => None,
        })
    }
}

impl layers::Host for PluginState {
    fn set_layer(&mut self, data: w::LayerData) -> Hosted<()> {
        if let Err(e) = caps::check_layer(&data) {
            return Ok(Err(e.into()));
        }
        let layer = p::LayerData {
            layer: data.layer,
            features: data.features.into_iter().map(Into::into).collect(),
            times: Vec::new(),
        };
        self.send_layer(layer)
    }

    fn remove_layer(&mut self, layer: String) -> Hosted<()> {
        self.ask_done(p::Request::RemoveLayer(layer))
    }
}

impl PluginState {
    /// A layer to the engine: one message if it fits, else numbered parts
    /// and a commit (the plugin still makes one call). The sizes are all
    /// checked before the first part goes, so a refusal sends nothing.
    fn send_layer(&mut self, layer: p::LayerData) -> Hosted<()> {
        let requests = match caps::layer_requests(layer) {
            Ok(r) => r,
            Err(e) => return Ok(Err(e.into())),
        };
        for r in requests {
            match self.ask_done(r)? {
                Ok(()) => {}
                Err(e) => return Ok(Err(e)),
            }
        }
        Ok(Ok(()))
    }
}

impl timed_layers::Host for PluginState {
    fn set_timed_layer(&mut self, data: timed_layers::TimedLayerData) -> Hosted<()> {
        // Split into the plain layer the checks and the parts know, and the
        // ranges that travel with its features. The count limits are checked
        // on the plugin's own data first, as for a plain layer.
        let mut times = Vec::with_capacity(data.features.len());
        let mut features = Vec::with_capacity(data.features.len());
        for t in data.features {
            times.push(p::TimeRange {
                from_ms: t.from_ms,
                to_ms: t.to_ms,
            });
            features.push(t.feature);
        }
        let plain = w::LayerData {
            layer: data.layer,
            features,
        };
        if let Err(e) = caps::check_layer(&plain) {
            return Ok(Err(e.into()));
        }
        let layer = p::LayerData {
            layer: plain.layer,
            features: plain.features.into_iter().map(Into::into).collect(),
            times,
        };
        self.send_layer(layer)
    }
}

impl ui::Host for PluginState {
    fn set_panel(&mut self, panel: String, tree: w::UiTree) -> Hosted<()> {
        match caps::flat_to_tree(tree) {
            Ok(tree) => self.ask_done(p::Request::SetPanel { panel, tree }),
            Err(e) => Ok(Err(self.refused_panel(&panel, e))),
        }
    }

    fn update_node(&mut self, panel: String, node: w::UiTree) -> Hosted<()> {
        match caps::flat_to_tree(node) {
            Ok(node) => self.ask_done(p::Request::UpdateNode { panel, node }),
            Err(e) => Ok(Err(self.refused_panel(&panel, e))),
        }
    }

    fn set_chart_buttons(&mut self, buttons: Vec<w::ChartButton>) -> Hosted<()> {
        let buttons = buttons.into_iter().map(Into::into).collect();
        self.ask_done(p::Request::SetChartButtons(buttons))
    }

    fn open_panel(&mut self, panel: String) -> Hosted<()> {
        self.ask_done(p::Request::OpenPanel(panel))
    }

    fn close_panel(&mut self) -> Hosted<()> {
        self.ask_done(p::Request::ClosePanel)
    }
}

impl notices::Host for PluginState {
    fn raise(&mut self, n: w::Notice) -> Hosted<()> {
        self.ask_done(p::Request::Notice(n.into()))
    }
}

impl drafts::Host for PluginState {
    fn propose(&mut self, proposal: w::DraftProposal) -> Hosted<String> {
        self.ask_with(p::Request::Propose(proposal.into()), |r| match r {
            p::Reply::Proposed { draft } => Some(draft),
            _ => None,
        })
    }
}

impl route_drafts::Host for PluginState {
    fn propose_route(
        &mut self,
        name: String,
        points: Vec<route_drafts::RoutePoint>,
        note: Option<String>,
    ) -> Hosted<String> {
        let data = p::ProposedData::NewNamedRoute(p::NamedRouteData {
            name,
            points: points.into_iter().map(Into::into).collect(),
        });
        self.ask_with(
            p::Request::Propose(p::DraftProposal { data, note }),
            |r| match r {
                p::Reply::Proposed { draft } => Some(draft),
                _ => None,
            },
        )
    }
}

impl net::Host for PluginState {
    fn start_fetch(&mut self, req: w::FetchRequest) -> Hosted<u64> {
        if self.call.job.is_none() {
            return Ok(Err(w::HostError::NotAllowed));
        }
        if self.fetches.len() >= MAX_STARTED_FETCHES {
            return Ok(Err(w::HostError::Busy));
        }
        Ok(
            match self.send_request(p::Request::StartFetch(req.into()))? {
                Err(e) => Err(e.into()),
                Ok((req, rx)) => {
                    self.next_fetch += 1;
                    self.fetches.push(StartedFetch {
                        number: self.next_fetch,
                        req,
                        rx,
                    });
                    Ok(self.next_fetch)
                }
            },
        )
    }

    fn fetch(&mut self, req: w::FetchRequest) -> Hosted<w::FetchResponse> {
        self.ask_with(p::Request::Fetch(req.into()), fetched)
    }
}

fn fetched(r: p::Reply) -> Option<w::FetchResponse> {
    match r {
        p::Reply::Fetched {
            status,
            headers,
            body,
            file_bytes,
        } => Some(w::FetchResponse {
            status,
            headers,
            body,
            file_bytes,
        }),
        _ => None,
    }
}

impl jobs::Host for PluginState {
    fn start(&mut self, name: String, args: Vec<(String, w::Value)>) -> Hosted<u64> {
        let args = args.into_iter().map(|(n, v)| (n, v.into())).collect();
        self.ask_with(p::Request::StartJob { name, args }, |r| match r {
            p::Reply::JobStarted { job } => Some(job),
            _ => None,
        })
    }

    fn wait(&mut self, job: u64, ms: u32) -> Hosted<w::Wake> {
        if self.call.job != Some(job) {
            return Ok(Err(w::HostError::NotAllowed));
        }
        let now = || self.host.clock.now();
        let end = now() + Duration::from_millis(u64::from(ms.min(MAX_WAIT_MS)));
        let mut ask_at = now();
        loop {
            self.check_alive()?;
            if self.shared.is_cancelled(job) {
                return Ok(Ok(w::Wake::Cancelled));
            }
            if let Some(wake) = self.fetch_answered()? {
                return Ok(Ok(wake));
            }
            if self.host.clock.now() >= ask_at {
                match self.ask(p::Request::NextPress { job })? {
                    Err(e) => return Ok(Err(e.into())),
                    Ok(p::Reply::Press(Some(press))) => {
                        return Ok(Ok(w::Wake::Press(w::PanelPress {
                            panel: press.panel,
                            node: press.node,
                            action: press.action.into(),
                        })));
                    }
                    Ok(p::Reply::Press(None)) => {}
                    Ok(_) => return Ok(Err(mismatch())),
                }
                ask_at = self.host.clock.now() + PRESS_POLL;
            }
            let left = end.saturating_sub(self.host.clock.now());
            if left.is_zero() {
                return Ok(Ok(w::Wake::Nothing));
            }
            std::thread::sleep(left.min(WAIT_POLL));
        }
    }

    fn progress(&mut self, job: u64, fraction: Option<f32>, text: String) -> Hosted<()> {
        self.ask_done(p::Request::Progress {
            job,
            fraction,
            text,
        })
    }

    fn is_cancelled(&mut self, job: u64) -> wasmtime::Result<bool> {
        Ok(self.shared.is_cancelled(job))
    }
}

impl forecasts::Host for PluginState {
    fn ask(&mut self, want: forecasts::Want) -> Hosted<u64> {
        // The offers would have nowhere to go.
        if !self.shared.has_forecast_guest() {
            return Ok(Err(w::HostError::Unavailable(
                "this plugin does not export forecast-guest".into(),
            )));
        }
        self.ask_with(p::Request::ForecastAsk(want.into()), |r| match r {
            p::Reply::ForecastAsked { ask } => Some(ask),
            _ => None,
        })
    }

    fn answer(&mut self, ask: u64, offers: Vec<forecasts::Offer>) -> Hosted<()> {
        let offers = offers.into_iter().map(Into::into).collect();
        self.ask_done(p::Request::ForecastAnswer { ask, offers })
    }

    fn get(&mut self, ask: u64, offer: String) -> Hosted<()> {
        self.ask_done(p::Request::ForecastGet { ask, offer })
    }

    fn cancel(&mut self, ask: u64) -> Hosted<()> {
        self.ask_done(p::Request::ForecastCancel { ask })
    }
}

impl files::Host for PluginState {
    fn pick_file(
        &mut self,
        title: String,
        extensions: Vec<String>,
    ) -> Hosted<Option<Resource<PickedFile>>> {
        let reply = match self.ask_person(p::Request::PickFile { title, extensions })? {
            Ok(a) => a,
            Err(e) => return Ok(Err(e.into())),
        };
        match reply {
            p::Reply::Cancelled => Ok(Ok(None)),
            p::Reply::Picked {
                pick,
                name,
                size_bytes,
            } => {
                let res = self.table.push(PickedFile {
                    pick,
                    name,
                    size_bytes,
                })?;
                Ok(Ok(Some(res)))
            }
            _ => Ok(Err(mismatch())),
        }
    }
}

impl files::HostPickedFile for PluginState {
    fn name(&mut self, this: Resource<PickedFile>) -> wasmtime::Result<String> {
        Ok(self.table.get(&this)?.name.clone())
    }

    fn size_bytes(&mut self, this: Resource<PickedFile>) -> wasmtime::Result<u64> {
        Ok(self.table.get(&this)?.size_bytes)
    }

    fn read(&mut self, this: Resource<PickedFile>, offset: u64, len: u64) -> Hosted<Vec<u8>> {
        let pick = self.table.get(&this)?.pick;
        // A read returns what is there, at most one part, so a long ask is
        // cut and the plugin reads on from where it stopped.
        let len = u32::try_from(len.min(p::MAX_FILE_PART_BYTES as u64)).unwrap_or(u32::MAX);
        self.ask_with(p::Request::PickedRead { pick, offset, len }, |r| match r {
            p::Reply::Bytes(b) if b.len() <= p::MAX_FILE_PART_BYTES => Some(b),
            _ => None,
        })
    }

    fn drop(&mut self, this: Resource<PickedFile>) -> wasmtime::Result<()> {
        let f = self.table.delete(this)?;
        // The engine holds the open file: tell it to let go. No answer is
        // asked for (request number 0 is never one the host waits on), and
        // the send ends if the call must end. A drop that is not heard
        // changes nothing the plugin sees: the engine lets go of every
        // picked file when the plugin stops.
        let _ = self.host.out.send_while(
            FromHost::Request {
                plugin: self.shared.id.clone(),
                req: p::ReqId(0),
                request: p::Request::PickedClose { pick: f.pick },
            },
            || self.check_alive(),
        );
        Ok(())
    }
}

impl storage::Host for PluginState {
    fn read(&mut self, name: String, offset: u64, len: u32) -> Hosted<Vec<u8>> {
        let op = p::StorageOp::Read { name, offset, len };
        self.ask_with(p::Request::Storage(op), |r| match r {
            p::Reply::Bytes(b) if b.len() <= p::MAX_FILE_PART_BYTES => Some(b),
            _ => None,
        })
    }

    fn write(&mut self, name: String, offset: u64, data: Vec<u8>) -> Hosted<()> {
        let op = p::StorageOp::Write { name, offset, data };
        self.ask_done(p::Request::Storage(op))
    }

    fn set_size(&mut self, name: String, size_bytes: u64) -> Hosted<()> {
        let op = p::StorageOp::SetSize { name, size_bytes };
        self.ask_done(p::Request::Storage(op))
    }

    fn size(&mut self, name: String) -> Hosted<Option<u64>> {
        let op = p::StorageOp::Size { name };
        self.ask_with(p::Request::Storage(op), |r| match r {
            p::Reply::Size(n) => Some(n),
            _ => None,
        })
    }

    fn list(&mut self) -> Hosted<Vec<storage::StoredFile>> {
        self.ask_with(p::Request::Storage(p::StorageOp::List), |r| match r {
            p::Reply::Stored(v) => Some(
                v.into_iter()
                    .map(|f| storage::StoredFile {
                        name: f.name,
                        size_bytes: f.size_bytes,
                    })
                    .collect(),
            ),
            _ => None,
        })
    }

    fn remove(&mut self, name: String) -> Hosted<()> {
        self.ask_done(p::Request::Storage(p::StorageOp::Remove { name }))
    }

    fn rename(&mut self, from: String, to: String) -> Hosted<()> {
        self.ask_done(p::Request::Storage(p::StorageOp::Rename { from, to }))
    }
}

// ---------------------------------------------------------------- fields

/// Numbers for the uploads of fields (one process, so two plugins never
/// share one; a plugin may have two uploads in flight).
static NEXT_UPLOAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// How often a read starts again when the field changed between its parts.
const READ_TRIES: u32 = 3;

impl PluginState {
    /// The test kit's own answer, when it gave one (it plays the engine).
    #[cfg(feature = "testkit")]
    fn kit(&self) -> Option<&dyn crate::testkit::UnstableServices> {
        self.host.unstable.as_ref().map(|u| &*u.0)
    }

    /// A field to the engine in parts, as many as it takes: the plugin
    /// makes one call. All rules are checked before the first part goes.
    fn send_field(
        &mut self,
        replaces: Option<String>,
        meta: fields::FieldMeta,
        data: Vec<fields::Grid>,
    ) -> Hosted<String> {
        let upload = NEXT_UPLOAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed) & 0x7fff_ffff;
        let parts = match caps::field_upload(upload, replaces, meta.into(), &data) {
            Ok(p) => p,
            Err(e) => return Ok(Err(e.into())),
        };
        let mut id = None;
        for r in parts {
            match self.ask(r)? {
                Err(e) => {
                    // Tell the engine to drop what it holds of this field
                    // (its answer does not matter: a lost abort is covered
                    // by the next field's first part).
                    let _ = self.ask(p::Request::FieldAbort { upload })?;
                    return Ok(Err(e.into()));
                }
                Ok(p::Reply::FieldId(i)) => id = Some(i),
                Ok(_) => {}
            }
        }
        Ok(id.ok_or_else(mismatch))
    }

    /// All parts of the answer to a read, put together (the plugin makes
    /// one call). A field that changed between two parts starts the read
    /// again; after three tries the plugin is told "busy".
    fn read_all(
        &mut self,
        id: String,
        area: p::Bbox,
        from_ms: i64,
        to_ms: i64,
    ) -> Hosted<fields::GridSet> {
        let ask_part = |this: &mut PluginState, part: u32, generation: u64| {
            this.ask(p::Request::FieldsRead {
                id: id.clone(),
                area,
                from_ms,
                to_ms,
                part,
                generation,
            })
        };
        'tries: for _ in 0..READ_TRIES {
            let first = match ask_part(self, 0, 0)? {
                Err(e) => return Ok(Err(e.into())),
                Ok(p::Reply::GridPart(g)) => g,
                Ok(_) => return Ok(Err(mismatch())),
            };
            let Some(head) = first.head.clone() else {
                return Ok(Err(mismatch()));
            };
            let (parts, generation) = (first.parts, first.generation);
            let mut bytes = first.values_le;
            // The answer cannot be larger than a plugin may hold.
            let cap = usize::try_from(p::MAX_FIELD_PLUGIN_BYTES).unwrap_or(usize::MAX);
            if parts == 0
                || (parts as usize).saturating_mul(p::MAX_FIELD_PART_BYTES)
                    > cap + p::MAX_FIELD_PART_BYTES
            {
                return Ok(Err(mismatch()));
            }
            for part in 1..parts {
                match ask_part(self, part, generation)? {
                    Err(p::HostError::Busy) => continue 'tries,
                    Err(e) => return Ok(Err(e.into())),
                    Ok(p::Reply::GridPart(g))
                        if g.parts == parts && g.generation == generation && g.head.is_none() =>
                    {
                        bytes.extend_from_slice(&g.values_le);
                    }
                    Ok(_) => return Ok(Err(mismatch())),
                }
            }
            let Some(values) = p::le_to_floats(&bytes) else {
                return Ok(Err(mismatch()));
            };
            let steps = head.valid_times_ms.len();
            let per = steps.max(1);
            if steps == 0 || values.is_empty() || !values.len().is_multiple_of(per) {
                return Ok(Err(mismatch()));
            }
            let each = values.len() / per;
            let grids = values
                .chunks(each)
                .map(|c| fields::Grid {
                    area: head.area.into(),
                    columns: head.columns,
                    rows: head.rows,
                    values: c.to_vec(),
                })
                .collect();
            return Ok(Ok(fields::GridSet {
                run_time_ms: head.run_time_ms,
                valid_times_ms: head.valid_times_ms,
                grids,
            }));
        }
        Ok(Err(w::HostError::Busy))
    }
}

impl fields::Host for PluginState {
    fn show(&mut self, list: Vec<fields::FieldShow>) -> Hosted<()> {
        let list = list
            .into_iter()
            .map(|s| p::FieldShow {
                field: s.field,
                look: match s.look {
                    fields::FieldLook::Barbs => p::LookName::Barbs,
                    fields::FieldLook::Arrows => p::LookName::Arrows,
                    fields::FieldLook::Isolines => p::LookName::Isolines,
                    fields::FieldLook::IsolinesFine => p::LookName::IsolinesFine,
                    fields::FieldLook::Shading => p::LookName::Shading,
                    fields::FieldLook::Numbers => p::LookName::Numbers,
                },
            })
            .collect();
        self.ask_done(p::Request::FieldsShow(list))
    }

    fn list_fields(&mut self) -> Hosted<Vec<fields::FieldInfo>> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.list_fields());
        }
        self.ask_with(p::Request::FieldsList, |r| match r {
            p::Reply::Fields(v) => Some(v.into_iter().map(Into::into).collect()),
            _ => None,
        })
    }

    fn publish(&mut self, meta: fields::FieldMeta, data: Vec<fields::Grid>) -> Hosted<String> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.publish(meta, data));
        }
        self.send_field(None, meta, data)
    }

    fn replace(
        &mut self,
        field_id: String,
        meta: fields::FieldMeta,
        data: Vec<fields::Grid>,
    ) -> Hosted<()> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.replace(field_id, meta, data));
        }
        if let Err(e) = p::check_short_id(&field_id, "field id") {
            return Ok(Err(p::HostError::InvalidInput(e).into()));
        }
        Ok(self.send_field(Some(field_id), meta, data)?.map(|_| ()))
    }

    fn remove(&mut self, field_id: String) -> Hosted<()> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.remove(field_id));
        }
        self.ask_done(p::Request::FieldRemove(field_id))
    }

    fn remove_dataset(&mut self, dataset: String) -> Hosted<()> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.remove_dataset(dataset));
        }
        self.ask_done(p::Request::FieldRemoveDataset(dataset))
    }

    fn sample(
        &mut self,
        field_ids: Vec<String>,
        points: Vec<w::LatLon>,
        time_ms: i64,
    ) -> Hosted<Vec<Vec<f32>>> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.sample(field_ids, points, time_ms));
        }
        let want = field_ids.len();
        let req = p::Request::FieldsSample {
            ids: field_ids,
            points: points.into_iter().map(Into::into).collect(),
            time_ms,
        };
        self.ask_with(req, |r| match r {
            p::Reply::Samples(v) if v.len() == want => v
                .into_iter()
                .map(|s| p::le_to_floats(&s.0))
                .collect::<Option<Vec<_>>>(),
            _ => None,
        })
    }

    fn read_grid(
        &mut self,
        field_id: String,
        area: fields::Bbox,
        from_ms: i64,
        to_ms: i64,
    ) -> Hosted<fields::GridSet> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.read_grid(field_id, area, from_ms, to_ms));
        }
        let mut req = p::Request::FieldsRead {
            id: field_id.clone(),
            area: area.into(),
            from_ms,
            to_ms,
            part: 0,
            generation: 0,
        };
        // The same checks as every request, before the first part is asked.
        if let Err(e) = caps::check_request(&mut req) {
            return Ok(Err(e.into()));
        }
        self.read_all(field_id, area.into(), from_ms, to_ms)
    }
}

// ---------------------------------------------------------------- chart-query

impl chart_query::Host for PluginState {
    fn check_segments(
        &mut self,
        segments: Vec<chart_query::Segment>,
        options: chart_query::CheckOptions,
    ) -> Hosted<Vec<chart_query::SegmentResult>> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.check_segments(segments, options));
        }
        let want = segments.len();
        let req = p::Request::ChartCheck {
            segments: segments.into_iter().map(Into::into).collect(),
            options: options.into(),
        };
        self.ask_with(req, |r| match r {
            // One answer per segment, or the call fails.
            p::Reply::ChartResults(v) if v.len() == want => {
                Some(v.into_iter().map(Into::into).collect())
            }
            _ => None,
        })
    }

    fn safety_mask(
        &mut self,
        area: chart_query::MaskArea,
        cell_deg: f64,
        options: chart_query::CheckOptions,
    ) -> Hosted<chart_query::SafetyGrid> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.safety_mask(area, cell_deg, options));
        }
        let req = p::Request::ChartMask {
            area: area.into(),
            cell_deg,
            options: options.into(),
        };
        let area_asked: p::MaskArea = area.into();
        self.ask_with(req, |r| match r {
            p::Reply::ChartGrid(g) if g.area == area_asked && g.cell_deg == cell_deg => {
                // The cells must be as many as the grid says.
                let n = u64::from(g.columns) * u64::from(g.rows);
                (g.cells.len() as u64 == n.div_ceil(4)).then(|| g.into())
            }
            _ => None,
        })
    }

    fn safety_depth_m(&mut self) -> Hosted<f64> {
        #[cfg(feature = "testkit")]
        if let Some(u) = self.kit() {
            return Ok(u.safety_depth_m());
        }
        self.ask_with(p::Request::ChartSafetyDepth, |r| match r {
            p::Reply::ChartDepth(d) if d.is_finite() => Some(d),
            _ => None,
        })
    }
}
