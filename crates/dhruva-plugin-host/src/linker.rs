// SPDX-License-Identifier: Apache-2.0 OR MIT
//! What a plugin may call. Each host import is either answered here
//! (`settings.get`, `jobs.is-cancelled`) or becomes a `FromHost::Request`
//! that the calling worker waits on, bounded by the call's own deadline.

use crate::caps;
use crate::store::{Answer, PickedFile, PluginState};
use dhruva_plugin_protocol::{self as p, FromHost};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::time::Duration;
use wasmtime::component::{HasSelf, Linker, Resource};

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
    drafts, files, jobs, layers, log, nav, net, notices, routes, settings, types as w, ui,
};

/// The API version told to a plugin in `init-context`.
pub const API_VERSION: &str = "0.1.0";

/// How often a worker waiting for the engine looks at its deadline.
const WAIT_POLL: Duration = Duration::from_millis(50);

/// The linker for every plugin: WASI 0.2 without network, env, args or
/// stdin, and the Dhruva interfaces.
pub fn build_linker(engine: &wasmtime::Engine) -> wasmtime::Result<Linker<PluginState>> {
    let mut linker = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
    bindings::Plugin::add_to_linker::<PluginState, HasSelf<PluginState>>(&mut linker, |s| s)?;
    Ok(linker)
}

type Hosted<T> = wasmtime::Result<Result<T, w::HostError>>;

fn mismatch() -> w::HostError {
    w::HostError::Failed("the engine sent a reply that does not fit the request".into())
}

impl PluginState {
    /// Send a request to the engine and wait for its reply. The outer error
    /// is a trap (deadline, cancel grace, unload or shutdown); the inner is a
    /// refusal the plugin can see.
    fn ask(
        &mut self,
        mut req: p::Request,
    ) -> wasmtime::Result<Result<(p::Reply, Option<OwnedFd>), p::HostError>> {
        if let Err(e) = caps::check_request(&mut req) {
            return Ok(Err(e));
        }
        self.check_alive()?;
        let (id, rx) = self.host.register();
        let sent = self.host.out.send(FromHost::Request {
            plugin: self.shared.id.clone(),
            req: id,
            request: req,
        });
        if !sent {
            self.host.forget(id);
            return Err(wasmtime::Trap::Interrupt.into());
        }
        loop {
            match rx.recv_timeout(WAIT_POLL) {
                Ok(Answer { result, file }) => return Ok(result.map(|r| (r, file))),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if let Err(e) = self.check_alive() {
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

    /// `ask`, then `f` on the reply (and file handle); `f` gives `None` for
    /// a reply of the wrong kind.
    fn ask_with<T>(
        &mut self,
        req: p::Request,
        f: impl FnOnce(p::Reply, Option<OwnedFd>) -> Option<T>,
    ) -> Hosted<T> {
        Ok(match self.ask(req)? {
            Err(e) => Err(e.into()),
            Ok((reply, file)) => f(reply, file).ok_or_else(mismatch),
        })
    }

    /// For requests whose answer is "done".
    fn ask_done(&mut self, req: p::Request) -> Hosted<()> {
        self.ask_with(req, |r, _| matches!(r, p::Reply::Done).then_some(()))
    }
}

// ---------------------------------------------------------------- interfaces

impl w::Host for PluginState {}

impl log::Host for PluginState {
    fn log(&mut self, line: w::LogLine) -> wasmtime::Result<()> {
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
        self.ask_with(p::Request::ReadFix, |r, _| match r {
            p::Reply::Fix(f) => Some(f.map(Into::into)),
            _ => None,
        })
    }

    fn magnetic_variation(&mut self, at: w::LatLon) -> Hosted<f64> {
        self.ask_with(p::Request::ReadVariation(at.into()), |r, _| match r {
            p::Reply::Variation { deg_east } => Some(deg_east),
            _ => None,
        })
    }
}

impl routes::Host for PluginState {
    fn list_routes(&mut self) -> Hosted<Vec<w::RouteSummary>> {
        self.ask_with(p::Request::ReadRoutes, |r, _| match r {
            p::Reply::Routes(v) => Some(v.into_iter().map(Into::into).collect()),
            _ => None,
        })
    }

    fn read_route(&mut self, id: String) -> Hosted<Option<w::RouteData>> {
        self.ask_with(p::Request::ReadRoute(id), |r, _| match r {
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
        self.ask_with(req, |r, _| match r {
            p::Reply::Marks(v) => Some(v.into_iter().map(Into::into).collect()),
            _ => None,
        })
    }

    fn read_mark(&mut self, id: String) -> Hosted<Option<w::MarkData>> {
        self.ask_with(p::Request::ReadMark(id), |r, _| match r {
            p::Reply::Mark(v) => Some(v.map(Into::into)),
            _ => None,
        })
    }

    fn list_tracks(&mut self, page: u32, page_size: u16) -> Hosted<w::TrackPage> {
        self.ask_with(p::Request::ReadTracks { page, page_size }, |r, _| match r {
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
        self.ask_with(req, |r, _| match r {
            p::Reply::Track(t) => Some(t.into()),
            _ => None,
        })
    }

    fn read_active(&mut self, max_points: u32) -> Hosted<w::ActiveState> {
        self.ask_with(p::Request::ReadActive { max_points }, |r, _| match r {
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
        };
        self.ask_done(p::Request::SetLayer(layer))
    }

    fn remove_layer(&mut self, layer: String) -> Hosted<()> {
        self.ask_done(p::Request::RemoveLayer(layer))
    }
}

impl ui::Host for PluginState {
    fn set_panel(&mut self, panel: String, tree: w::UiTree) -> Hosted<()> {
        match caps::flat_to_tree(tree) {
            Ok(tree) => self.ask_done(p::Request::SetPanel { panel, tree }),
            Err(e) => Ok(Err(e.into())),
        }
    }

    fn update_node(&mut self, panel: String, node: w::UiTree) -> Hosted<()> {
        match caps::flat_to_tree(node) {
            Ok(node) => self.ask_done(p::Request::UpdateNode { panel, node }),
            Err(e) => Ok(Err(e.into())),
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
        self.ask_with(p::Request::Propose(proposal.into()), |r, _| match r {
            p::Reply::Proposed { draft } => Some(draft),
            _ => None,
        })
    }
}

impl net::Host for PluginState {
    fn fetch(&mut self, req: w::FetchRequest) -> Hosted<w::FetchResponse> {
        self.ask_with(p::Request::Fetch(req.into()), |r, _| match r {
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
        let (reply, file) = match self.ask(p::Request::PickFile { title, extensions })? {
            Ok(a) => a,
            Err(e) => return Ok(Err(e.into())),
        };
        match reply {
            p::Reply::Cancelled => Ok(Ok(None)),
            p::Reply::File(_) => {
                let Some(fd) = file else {
                    return Ok(Err(w::HostError::Failed(
                        "the engine sent no file handle".into(),
                    )));
                };
                let picked = picked_from_fd(fd);
                let res = self.table.push(picked)?;
                Ok(Ok(Some(res)))
            }
            _ => Ok(Err(mismatch())),
        }
    }
}

/// The file the user picked: its name (from the handle's path, if the system
/// shows it) and size.
fn picked_from_fd(fd: OwnedFd) -> PickedFile {
    let name = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd()))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "file".to_string());
    let file = std::fs::File::from(fd);
    let size_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
    PickedFile {
        name,
        file,
        size_bytes,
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
        let f = self.table.get(&this)?;
        // A read returns what is there, so a long ask is cut to the cap and
        // the plugin reads on from where it stopped.
        let want = len
            .min(caps::MAX_FILE_READ_BYTES)
            .min(f.size_bytes.saturating_sub(offset));
        let mut buf = vec![0u8; usize::try_from(want).unwrap_or(0)];
        let mut got = 0;
        while got < buf.len() {
            match f.file.read_at(&mut buf[got..], offset + got as u64) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    return Ok(Err(w::HostError::Failed(format!(
                        "cannot read the file: {e}"
                    ))));
                }
            }
        }
        buf.truncate(got);
        Ok(Ok(buf))
    }

    fn drop(&mut self, this: Resource<PickedFile>) -> wasmtime::Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}
