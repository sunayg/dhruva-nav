// SPDX-License-Identifier: Apache-2.0 OR MIT
//! What a plugin may call. Each host import is either answered here
//! (`settings.get`, `jobs.is-cancelled`) or becomes a `FromHost::Request`
//! that the calling worker waits on, bounded by the call's own deadline.

use crate::caps;
use crate::store::{Answer, PickedFile, PluginState};
use dhruva_plugin_protocol::{self as p, FromHost};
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

/// Bindings for the reserved, unstable interfaces, for the test kit's fakes
/// (feature `testkit`). The types of `types` are the ones above.
#[cfg(feature = "testkit")]
pub mod unstable_bindings {
    wasmtime::component::bindgen!({
        path: "wit-testkit",
        world: "unstable-services",
        imports: { default: trappable },
        with: {
            "dhruva:plugin/types": crate::linker::bindings::dhruva::plugin::types,
        },
    });
}

use bindings::dhruva::plugin::{
    drafts, files, jobs, layers, log, nav, net, notices, route_drafts, routes, settings, storage,
    timed_layers, types as w, ui,
};

/// The API version told to a plugin in `init-context`.
pub const API_VERSION: &str = "0.1.0";

/// How often a worker waiting for the engine looks at its deadline.
const WAIT_POLL: Duration = Duration::from_millis(50);

/// The linker for every plugin: WASI 0.2 without network, env, args, stdin
/// or any folder, and the Dhruva interfaces.
///
/// `unstable` (only with the `testkit` feature) also links the reserved
/// `fields` and `chart-query` interfaces, answered by the test kit's fakes.
pub fn build_linker(
    engine: &wasmtime::Engine,
    unstable: bool,
) -> wasmtime::Result<Linker<PluginState>> {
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
    #[cfg(feature = "testkit")]
    if unstable {
        let mut opts = unstable_bindings::LinkOptions::default();
        opts.fields(true).chart_query(true);
        unstable_bindings::UnstableServices::add_to_linker::<PluginState, HasSelf<PluginState>>(
            &mut linker,
            &opts,
            |s| s,
        )?;
    }
    #[cfg(not(feature = "testkit"))]
    let _ = unstable;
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

    /// Send a request to the engine and wait for its reply. The outer error
    /// is a trap (deadline, cancel grace, unload or shutdown); the inner is a
    /// refusal the plugin can see.
    fn ask(&mut self, mut req: p::Request) -> wasmtime::Result<Result<p::Reply, p::HostError>> {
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
    fn fetch(&mut self, req: w::FetchRequest) -> Hosted<w::FetchResponse> {
        self.ask_with(p::Request::Fetch(req.into()), |r| match r {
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
        })
    }
}

impl jobs::Host for PluginState {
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

impl files::Host for PluginState {
    fn pick_file(
        &mut self,
        title: String,
        extensions: Vec<String>,
    ) -> Hosted<Option<Resource<PickedFile>>> {
        let reply = match self.ask(p::Request::PickFile { title, extensions })? {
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

// ---------------------------------------------------------------- reserved interfaces

/// The reserved interfaces exist in the linker only when the test kit gave
/// the host its fakes; they are never offered otherwise.
#[cfg(feature = "testkit")]
impl PluginState {
    fn unstable(&self) -> Result<&dyn crate::testkit::UnstableServices, w::HostError> {
        match &self.host.unstable {
            Some(u) => Ok(&*u.0),
            None => Err(w::HostError::Unavailable(
                "this service is not available yet".into(),
            )),
        }
    }
}

#[cfg(feature = "testkit")]
impl unstable_bindings::dhruva::plugin::fields::Host for PluginState {
    fn list_fields(&mut self) -> Hosted<Vec<unstable_bindings::dhruva::plugin::fields::FieldInfo>> {
        Ok(self.unstable().and_then(|u| u.list_fields()))
    }

    fn publish(
        &mut self,
        meta: unstable_bindings::dhruva::plugin::fields::FieldMeta,
        data: Vec<unstable_bindings::dhruva::plugin::fields::Grid>,
    ) -> Hosted<String> {
        Ok(self.unstable().and_then(|u| u.publish(meta, data)))
    }

    fn replace(
        &mut self,
        field_id: String,
        meta: unstable_bindings::dhruva::plugin::fields::FieldMeta,
        data: Vec<unstable_bindings::dhruva::plugin::fields::Grid>,
    ) -> Hosted<()> {
        Ok(self
            .unstable()
            .and_then(|u| u.replace(field_id, meta, data)))
    }

    fn remove(&mut self, field_id: String) -> Hosted<()> {
        Ok(self.unstable().and_then(|u| u.remove(field_id)))
    }

    fn remove_dataset(&mut self, dataset: String) -> Hosted<()> {
        Ok(self.unstable().and_then(|u| u.remove_dataset(dataset)))
    }

    fn sample(
        &mut self,
        field_ids: Vec<String>,
        points: Vec<w::LatLon>,
        time_ms: i64,
    ) -> Hosted<Vec<Vec<f32>>> {
        Ok(self
            .unstable()
            .and_then(|u| u.sample(field_ids, points, time_ms)))
    }

    fn read_grid(
        &mut self,
        field_id: String,
        area: unstable_bindings::dhruva::plugin::fields::Bbox,
        from_ms: i64,
        to_ms: i64,
    ) -> Hosted<unstable_bindings::dhruva::plugin::fields::GridSet> {
        Ok(self
            .unstable()
            .and_then(|u| u.read_grid(field_id, area, from_ms, to_ms)))
    }
}

#[cfg(feature = "testkit")]
impl unstable_bindings::dhruva::plugin::chart_query::Host for PluginState {
    fn check_segments(
        &mut self,
        segments: Vec<unstable_bindings::dhruva::plugin::chart_query::Segment>,
        options: unstable_bindings::dhruva::plugin::chart_query::CheckOptions,
    ) -> Hosted<Vec<unstable_bindings::dhruva::plugin::chart_query::SegmentResult>> {
        Ok(self
            .unstable()
            .and_then(|u| u.check_segments(segments, options)))
    }

    fn safety_mask(
        &mut self,
        area: unstable_bindings::dhruva::plugin::chart_query::MaskArea,
        cell_deg: f64,
        options: unstable_bindings::dhruva::plugin::chart_query::CheckOptions,
    ) -> Hosted<unstable_bindings::dhruva::plugin::chart_query::SafetyGrid> {
        Ok(self
            .unstable()
            .and_then(|u| u.safety_mask(area, cell_deg, options)))
    }

    fn safety_depth_m(&mut self) -> Hosted<f64> {
        Ok(self.unstable().and_then(|u| u.safety_depth_m()))
    }
}
