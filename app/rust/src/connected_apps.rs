// SPDX-License-Identifier: GPL-3.0-or-later

//! Settings › Connected apps: the list of let-in AI apps, the gate, and the
//! desk that answers them while Dhruva is open (`crate::live_desk`). The
//! gate has its own lock and takes no engine lock, so no alarm can wait on
//! an AI app. Linux only: elsewhere there are no apps.

#[cfg(target_os = "linux")]
mod vpn;

#[cfg(target_os = "linux")]
pub(crate) use linux::ConnectedApps;
#[cfg(not(target_os = "linux"))]
pub(crate) use other::ConnectedApps;

pub(crate) const SUPPORTED: bool = cfg!(target_os = "linux");

#[cfg(target_os = "linux")]
mod linux {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
    use std::thread;
    use std::time::Duration;

    use dhruva_ai_tools::gate::Via;
    use dhruva_ai_tools::gate::{Allow, AppGrant, AppKey, GateError, Grants, PluginGrant, own_dir};
    use dhruva_ai_tools::live::OpenDesk;
    use dhruva_ai_tools::look_ups::{look_ups, remove_look_ups};
    use dhruva_ai_tools::pairing::{PairingEvent, Window};
    use dhruva_ai_tools::vpn::{VpnKey, apps_in};
    use dhruva_engine::plugins::assist::AssistPlugin;
    use dhruva_engine::{DraftKind, Engine};
    use uuid::Uuid;

    use crate::api::{
        AppAllow, AppPlugin, BridgeError, BridgeErrorKind, ConnectedApp, GateEvent, GateEventKind,
        VpnChoice, VpnStatus,
    };
    use crate::connected_apps::vpn::Vpn;
    use crate::live_desk::LiveDesk;
    use crate::live_desk::plugins::May;

    const DAMAGED: &str = "The list of apps can't be read, so nobody is let in.";
    const SWITCHED_OFF: &str = "AI apps on other devices are switched off, \
                                so this proposal can't be approved.";
    /// How often the list is read for a change made in another window.
    const WATCH_EVERY: Duration = Duration::from_secs(5);
    const NICE: i32 = 10;
    /// The most closing Dhruva waits to write how drafts ended.
    const CLOSING: Duration = Duration::from_millis(500);

    type Sink = Box<dyn FnMut(GateEvent) -> bool + Send>;

    /// Who hears the gate. An event from a window that is no longer the
    /// current one is dropped.
    #[derive(Default)]
    struct Watch {
        window: u64,
        sink: Option<Sink>,
    }

    /// The desk that answers let-in apps, and its socket while one is let in.
    #[derive(Default)]
    struct Desk {
        closed: bool,
        live: Option<Arc<LiveDesk>>,
        open: Option<OpenDesk>,
        /// Why the socket last failed to start, so it is logged once.
        failed: Option<String>,
    }

    /// Whether `error` differs from the last one, which it replaces.
    pub(super) fn news(last: &mut Option<String>, error: &str) -> bool {
        let new = last.as_deref() != Some(error);
        *last = Some(error.to_string());
        new
    }

    pub(crate) struct ConnectedApps {
        data_dir: PathBuf,
        /// The MCP server's folder, for the look-ups.
        own_dir: Option<PathBuf>,
        /// Allow over a VPN, and the server it starts.
        vpn: Vpn,
        window: Mutex<Option<Window>>,
        watch: Arc<Mutex<Watch>>,
        desk: Arc<Mutex<Desk>>,
        /// Ends the list's watcher when dropped.
        watcher: Mutex<Option<Sender<()>>>,
        #[cfg(test)]
        test_pause: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    }

    /// Start the desk's socket when an app is let in, and take it away when
    /// none is. An unreadable list changes nothing.
    fn sync(desk: &Mutex<Desk>, data_dir: &Path) {
        let stopped = {
            let mut desk = lock(desk);
            let Some(live) = desk.live.clone() else {
                return;
            };
            match Grants::at(data_dir).list() {
                _ if desk.closed => return,
                Ok(apps) if apps.is_empty() => desk.open.take().map(|open| {
                    drop(open);
                    live
                }),
                Ok(_) => {
                    if desk.open.is_none() {
                        match OpenDesk::start(data_dir, live) {
                            Ok(open) => {
                                desk.open = Some(open);
                                desk.failed = None;
                            }
                            Err(e) => {
                                if news(&mut desk.failed, &e.to_string()) {
                                    eprintln!("dhruva: AI apps get no answers: {e}");
                                }
                            }
                        }
                    }
                    None
                }
                Err(_) => None,
            }
        };
        if let Some(live) = stopped {
            live.flush();
        }
    }

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn failed(e: GateError) -> BridgeError {
        let kind = match e {
            GateError::Changed => BridgeErrorKind::InvalidInput,
            // What was asked about is gone.
            GateError::NoSuchApp | GateError::NoRequest | GateError::Shut => {
                BridgeErrorKind::NotFound
            }
            GateError::InUse | GateError::AnotherWindow => BridgeErrorKind::Busy,
            _ => BridgeErrorKind::Store,
        };
        BridgeError {
            kind,
            message: e.to_string(),
        }
    }

    fn id(text: &str) -> Result<Uuid, BridgeError> {
        Uuid::parse_str(text).map_err(|_| BridgeError {
            kind: BridgeErrorKind::InvalidInput,
            message: format!("Bad id: {text}"),
        })
    }

    fn allow(a: AppAllow) -> Allow {
        Allow {
            routes: a.routes,
            position: a.position,
        }
    }

    /// The page's rows for `app`: the running plugins with tools, and those
    /// switched on that are not running.
    fn rows(app: &AppGrant, facts: &[AssistPlugin], live: Option<&LiveDesk>) -> Vec<AppPlugin> {
        let on = |p: &AssistPlugin| app.plugins.iter().any(|g| g.id == p.id && g.key == p.key);
        let needs = |position: bool, routes: bool| -> Vec<String> {
            [(position, "Position"), (routes, "Routes and marks")]
                .into_iter()
                .filter(|(needed, _)| *needed)
                .map(|(_, name)| name.to_string())
                .collect()
        };
        let mut rows: Vec<AppPlugin> = facts
            .iter()
            .map(|p| AppPlugin {
                id: p.id.clone(),
                name: p.name.clone(),
                on: on(p),
                needs: needs(p.needs_position, p.needs_routes),
                network: p.network,
            })
            .collect();
        for g in &app.plugins {
            if !facts.iter().any(|p| p.id == g.id) {
                let (name, network, (position, routes)) = live
                    .and_then(|l| l.installed(&g.id))
                    .unwrap_or_else(|| (g.id.clone(), g.network, (false, false)));
                rows.push(AppPlugin {
                    id: g.id.clone(),
                    name,
                    on: true,
                    needs: needs(position, routes),
                    network,
                });
            }
        }
        rows
    }

    fn event(e: PairingEvent) -> GateEvent {
        match e {
            PairingEvent::Request {
                id,
                name,
                code,
                device,
            } => GateEvent {
                kind: GateEventKind::Request,
                id: id.to_string(),
                name,
                code,
                device: device.map(|address| address.to_string()),
            },
            PairingEvent::Closed => GateEvent {
                kind: GateEventKind::Closed,
                id: String::new(),
                name: String::new(),
                code: String::new(),
                device: None,
            },
        }
    }

    fn forward(events: Receiver<PairingEvent>, watch: Arc<Mutex<Watch>>, window: u64) {
        while let Ok(e) = events.recv() {
            let mut watch = lock(&watch);
            if watch.window != window {
                return;
            }
            if let Some(sink) = &mut watch.sink
                && !sink(event(e))
            {
                watch.sink = None;
            }
        }
    }

    impl ConnectedApps {
        /// `data_dir` is the folder the engine was opened with.
        pub(crate) fn new(data_dir: &Path) -> Self {
            Self::with_own_dir(data_dir, own_dir())
        }

        pub(crate) fn with_own_dir(data_dir: &Path, own_dir: Option<PathBuf>) -> Self {
            Self {
                vpn: Vpn::new(data_dir, own_dir.clone()),
                data_dir: data_dir.to_path_buf(),
                own_dir,
                window: Mutex::default(),
                watch: Arc::default(),
                desk: Arc::default(),
                watcher: Mutex::default(),
                #[cfg(test)]
                test_pause: Mutex::default(),
            }
        }

        /// Answer let-in apps from `engine`, while there are any. Returns at
        /// once: the desk starts on a thread that watches the list, so that an
        /// app let in by another window is seen too.
        pub(crate) fn attach(&self, engine: &Arc<Engine>) {
            let live = LiveDesk::new(Arc::downgrade(engine), &self.data_dir, self.own_dir.clone());
            let (desk, data_dir) = (Arc::downgrade(&self.desk), self.data_dir.clone());
            live.when_empty(move || {
                if let Some(desk) = desk.upgrade() {
                    sync(&desk, &data_dir);
                }
            });
            #[cfg(test)]
            if let Some(pause) = lock(&self.test_pause).clone() {
                live.set_pause(pause);
            }
            lock(&self.desk).live = Some(live);
            // On its own thread: the engine and its watch wait for nothing.
            self.vpn.opened();
            let (desk, data_dir) = (Arc::downgrade(&self.desk), self.data_dir.clone());
            let (stop, stopped) = channel();
            *lock(&self.watcher) = Some(stop);
            let started = thread::Builder::new()
                .name("ai-watch".to_string())
                .spawn(move || {
                    // On Linux this is the calling thread alone.
                    let _ = rustix::process::setpriority_process(None, NICE);
                    while let Some(desk) = desk.upgrade() {
                        sync(&desk, &data_dir);
                        drop(desk);
                        if stopped.recv_timeout(WATCH_EVERY) != Err(RecvTimeoutError::Timeout) {
                            return;
                        }
                    }
                });
            if let Err(e) = started {
                eprintln!("dhruva: AI apps get no answers: {e}");
            }
        }

        pub(crate) fn live(&self) -> Option<Arc<LiveDesk>> {
            lock(&self.desk).live.clone()
        }

        /// Refused when `app` is not in now, or may no longer do what a draft
        /// of `kind` needs. `plugin`: the one a download draft is for.
        pub(crate) fn may_approve(
            &self,
            app: Uuid,
            draft: Uuid,
            kind: DraftKind,
            plugin: Option<&str>,
        ) -> Result<(), BridgeError> {
            let gone = |message: &str| BridgeError {
                kind: BridgeErrorKind::NotFound,
                message: message.to_string(),
            };
            let apps = apps_in(&self.data_dir).map_err(|_| gone(DAMAGED))?;
            match apps.iter().find(|a| a.id == app) {
                None => {
                    let listed = Grants::at(&self.data_dir)
                        .list()
                        .is_ok_and(|list| list.iter().any(|a| a.id == app));
                    Err(gone(if listed {
                        SWITCHED_OFF
                    } else {
                        "That app was removed, so its proposal is gone."
                    }))
                }
                Some(a) if kind == DraftKind::StartRoute && !a.allow.routes => Err(gone(
                    "That app may no longer use routes, so its proposal is gone.",
                )),
                // Taken back: its server got no answer in time.
                Some(_)
                    if matches!(kind, DraftKind::StartRoute | DraftKind::PluginRun)
                        && self.live().is_some_and(|l| !l.follow_waits(app, draft)) =>
                {
                    Err(gone("That proposal is gone."))
                }
                Some(_) if kind == DraftKind::PluginRun => {
                    let may = self
                        .live()
                        .zip(plugin)
                        .map(|(live, id)| live.may_use_now(app, id));
                    match may {
                        Some(May::Yes(_)) => Ok(()),
                        Some(May::NotRunning) => Err(BridgeError {
                            kind: BridgeErrorKind::InvalidInput,
                            message: "That plugin is not running.".to_string(),
                        }),
                        _ => Err(gone(
                            "That app may no longer use that plugin, so its proposal is gone.",
                        )),
                    }
                }
                Some(_) => Ok(()),
            }
        }

        /// A person said yes to an AI's draft, which is applied next.
        /// True if this call marked the draft as being approved.
        pub(crate) fn approving(&self, app: Uuid, draft: Uuid) -> bool {
            self.live().is_some_and(|live| live.approving(app, draft))
        }

        pub(crate) fn not_approved(&self, app: Uuid, draft: Uuid) {
            if let Some(live) = self.live() {
                live.not_approved(app, draft);
            }
        }

        /// Have the minder look now. Never waits.
        pub(crate) fn drafts_changed(&self) {
            let desk = match self.desk.try_lock() {
                Ok(desk) => desk,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                // It looks every 2 seconds anyway.
                Err(TryLockError::WouldBlock) => return,
            };
            if let Some(open) = &desk.open {
                open.wake();
            }
        }

        /// Write how AI drafts ended now, so a restart does not offer them.
        pub(crate) fn flush(&self) {
            if let Some(live) = self.live() {
                live.flush();
            }
        }

        #[cfg(test)]
        pub(crate) fn sync(&self) {
            sync(&self.desk, &self.data_dir);
        }

        #[cfg(test)]
        pub(crate) fn desk_open(&self) -> bool {
            lock(&self.desk).open.is_some()
        }

        #[cfg(test)]
        pub(crate) fn set_test_pause(&self, pause: Arc<dyn Fn() + Send + Sync>) {
            // Before `attach`: kept for the desk it makes.
            *lock(&self.test_pause) = Some(pause);
        }

        /// Hear the gate. The newest listener replaces any earlier one.
        pub(crate) fn listen(&self, send: impl FnMut(GateEvent) -> bool + Send + 'static) {
            lock(&self.watch).sink = Some(Box::new(send));
        }

        pub(crate) fn list(&self) -> Result<Vec<ConnectedApp>, BridgeError> {
            // Whatever is wrong with the list, nobody is let in.
            let apps = Grants::at(&self.data_dir).list().map_err(|_| BridgeError {
                kind: BridgeErrorKind::Store,
                message: DAMAGED.to_string(),
            })?;
            let live = self.live();
            let facts = live.as_ref().map_or_else(Vec::new, |l| l.assist_facts());
            Ok(apps
                .into_iter()
                .map(|app| ConnectedApp {
                    plugins: rows(&app, &facts, live.as_deref()),
                    last_used_ms: self.own_dir.as_deref().and_then(|own| {
                        look_ups(own, app.id)
                            .first()
                            .map(|l| l.at.timestamp_millis())
                    }),
                    id: app.id.to_string(),
                    name: app.name,
                    routes: app.allow.routes,
                    position: app.allow.position,
                    over_vpn: app.via == Via::Vpn,
                })
                .collect())
        }

        pub(crate) fn set(
            &self,
            app: &str,
            shown: AppAllow,
            wanted: AppAllow,
        ) -> Result<(), BridgeError> {
            Grants::at(&self.data_dir)
                .set_allow(id(app)?, allow(shown), allow(wanted))
                .map_err(failed)?;
            // A follow draft goes with the routes choice.
            self.flush();
            Ok(())
        }

        /// Let `app` use the plugin `plugin`, or stop it. It is let only if
        /// the app may already read what the plugin may remember.
        pub(crate) fn set_plugin(
            &self,
            app: &str,
            plugin: &str,
            on: bool,
        ) -> Result<(), BridgeError> {
            let app = id(app)?;
            let grants = Grants::at(&self.data_dir);
            let listed = grants.list().map_err(failed)?;
            let shown = listed.into_iter().find(|a| a.id == app);
            let shown = shown.ok_or_else(|| failed(GateError::NoSuchApp))?;
            let grant = if on {
                let facts = self.live().map_or_else(Vec::new, |l| l.assist_facts());
                let p = facts.into_iter().find(|p| p.id == plugin);
                let p = p.ok_or_else(|| BridgeError {
                    kind: BridgeErrorKind::NotFound,
                    message: "That plugin is not running.".to_string(),
                })?;
                let mut off = Vec::new();
                if p.needs_position && !shown.allow.position {
                    off.push("Position");
                }
                if p.needs_routes && !shown.allow.routes {
                    off.push("Routes and marks");
                }
                if !off.is_empty() {
                    return Err(BridgeError {
                        kind: BridgeErrorKind::InvalidInput,
                        message: format!("Turn on {} for this app first.", off.join(" and ")),
                    });
                }
                PluginGrant {
                    id: p.id,
                    key: p.key,
                    network: p.network,
                }
            } else {
                PluginGrant {
                    id: plugin.to_string(),
                    key: None,
                    network: false,
                }
            };
            grants
                .set_plugin(app, &shown.plugins, grant, on)
                .map_err(failed)?;
            // Its runs and download drafts go with the switch.
            self.flush();
            Ok(())
        }

        /// The plugin `plugin` was removed: it is off for every app.
        pub(crate) fn forget_plugin(&self, plugin: &str) {
            if let Err(e) = Grants::at(&self.data_dir).forget_plugin(plugin) {
                eprintln!("dhruva: AI apps keep their switch for a removed plugin: {e}");
            }
            self.flush();
        }

        pub(crate) fn remove(&self, app: &str) -> Result<(), BridgeError> {
            let app = id(app)?;
            let grants = Grants::at(&self.data_dir);
            let was = grants
                .list()
                .ok()
                .into_iter()
                .flatten()
                .find(|a| a.id == app);
            grants.remove(app).map_err(failed)?;
            // The key no longer works; a look-ups file left behind is harmless.
            if let Some(own) = &self.own_dir {
                let _ = remove_look_ups(own, app);
                // The server's saved key for it, if the app is on this
                // computer.
                if let Some(was) = was
                    && let Err(e) = AppKey::forget(own, &was.name, &was.key_sha256)
                {
                    eprintln!("dhruva: the key of a removed AI app is kept: {e}");
                }
            }
            if let Some(live) = self.live() {
                live.drop_app(app);
            }
            sync(&self.desk, &self.data_dir);
            Ok(())
        }

        /// Open the gate, or begin its 10 minutes again.
        pub(crate) fn open(&self) -> Result<(), BridgeError> {
            let mut held = lock(&self.window);
            let number = self.next_window();
            // The old one first: it holds the socket.
            *held = None;
            let (on, events) = channel();
            let watch = self.watch.clone();
            thread::Builder::new()
                .name("ai-gate-events".to_string())
                .spawn(move || forward(events, watch, number))
                .map_err(|e| failed(e.into()))?;
            *held = Some(Window::open(&self.data_dir, on).map_err(failed)?);
            Ok(())
        }

        pub(crate) fn close(&self) {
            let mut held = lock(&self.window);
            self.next_window();
            *held = None;
        }

        pub(crate) fn vpn_status(&self) -> Result<VpnStatus, BridgeError> {
            Ok(self.vpn.status())
        }

        pub(crate) fn set_vpn(&self, on: bool, pick: Option<VpnChoice>) -> Result<(), BridgeError> {
            self.vpn.set(on, pick.as_ref())
        }

        /// A new key for an app on another device, which the open gate then
        /// waits for.
        pub(crate) fn new_vpn_key(&self, name: &str) -> Result<String, BridgeError> {
            let key = VpnKey::make().map_err(failed)?;
            match &*lock(&self.window) {
                Some(window) => window.expect(name, &key).map_err(failed),
                None => Err(failed(GateError::Shut)),
            }?;
            Ok(key.shown())
        }

        #[cfg(test)]
        pub(crate) fn set_server_program(&self, program: &Path) {
            self.vpn.set_program(program);
        }

        fn next_window(&self) -> u64 {
            let mut watch = lock(&self.watch);
            watch.window += 1;
            watch.window
        }

        /// The person's answer to a request: `None` refuses it.
        pub(crate) fn answer(
            &self,
            request: &str,
            yes: Option<AppAllow>,
        ) -> Result<(), BridgeError> {
            let request = id(request)?;
            match &*lock(&self.window) {
                Some(window) => window.answer(request, yes.map(allow)).map_err(failed),
                None => Err(failed(GateError::Shut)),
            }?;
            // The first app let in starts the desk.
            sync(&self.desk, &self.data_dir);
            Ok(())
        }
    }

    impl Drop for ConnectedApps {
        /// Dhruva is closing. No worker and no check is waited for.
        fn drop(&mut self) {
            let live = {
                let mut desk = lock(&self.desk);
                desk.closed = true;
                desk.open = None;
                desk.live.take()
            };
            if let Some(live) = live {
                live.shut();
                live.close_flush(CLOSING);
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod other {
    use std::path::Path;
    use std::sync::Arc;

    use dhruva_engine::{DraftKind, Engine};
    use uuid::Uuid;

    use crate::api::{
        AppAllow, BridgeError, BridgeErrorKind, ConnectedApp, GateEvent, VpnChoice, VpnStatus,
    };

    pub(crate) struct ConnectedApps;

    fn unsupported() -> BridgeError {
        BridgeError {
            kind: BridgeErrorKind::InvalidInput,
            message: "Connected apps is only on Linux.".to_string(),
        }
    }

    impl ConnectedApps {
        pub(crate) fn new(_data_dir: &Path) -> Self {
            ConnectedApps
        }

        pub(crate) fn attach(&self, _engine: &Arc<Engine>) {}

        pub(crate) fn may_approve(
            &self,
            _app: Uuid,
            _draft: Uuid,
            _kind: DraftKind,
            _plugin: Option<&str>,
        ) -> Result<(), BridgeError> {
            Ok(())
        }

        pub(crate) fn approving(&self, _app: Uuid, _draft: Uuid) -> bool {
            false
        }

        pub(crate) fn not_approved(&self, _app: Uuid, _draft: Uuid) {}

        pub(crate) fn drafts_changed(&self) {}

        pub(crate) fn flush(&self) {}

        pub(crate) fn listen(&self, _send: impl FnMut(GateEvent) -> bool + Send + 'static) {}

        pub(crate) fn list(&self) -> Result<Vec<ConnectedApp>, BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn set(
            &self,
            _app: &str,
            _shown: AppAllow,
            _wanted: AppAllow,
        ) -> Result<(), BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn set_plugin(
            &self,
            _app: &str,
            _plugin: &str,
            _on: bool,
        ) -> Result<(), BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn forget_plugin(&self, _plugin: &str) {}

        pub(crate) fn remove(&self, _app: &str) -> Result<(), BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn open(&self) -> Result<(), BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn close(&self) {}

        pub(crate) fn vpn_status(&self) -> Result<VpnStatus, BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn set_vpn(
            &self,
            _on: bool,
            _pick: Option<VpnChoice>,
        ) -> Result<(), BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn new_vpn_key(&self, _name: &str) -> Result<String, BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn answer(
            &self,
            _request: &str,
            _yes: Option<AppAllow>,
        ) -> Result<(), BridgeError> {
            Err(unsupported())
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, channel};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use chrono::{TimeZone, Utc};
    use dhruva_ai_tools::gate::{AppKey, Grants};
    use dhruva_ai_tools::look_ups::{LookUp, add_look_up, look_ups};
    use dhruva_ai_tools::pairing::{Asked, ask};
    use dhruva_ai_tools::vpn::{Switch, save_switch};
    use dhruva_core::LatLon;
    use dhruva_engine::{
        AnchorState, DraftKind, Engine, EngineConfig, EngineEvent, FixSource, MobState,
        PositionFix, Route, Waypoint,
    };
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::ConnectedApps;
    use crate::api::{AppAllow, BridgeErrorKind, GateEvent, GateEventKind};

    const OFF: AppAllow = AppAllow {
        routes: false,
        position: false,
    };
    const WAIT: Duration = Duration::from_secs(5);

    fn apps(dir: &TempDir) -> (ConnectedApps, Receiver<GateEvent>) {
        let apps =
            ConnectedApps::with_own_dir(&dir.path().join("data"), Some(dir.path().join("own")));
        let (tx, rx) = channel();
        apps.listen(move |e| tx.send(e).is_ok());
        (apps, rx)
    }

    fn key(n: u8) -> AppKey {
        AppKey::from_bytes([n; 32])
    }

    #[test]
    fn a_request_is_shown_answered_and_listed() {
        let dir = TempDir::new().unwrap();
        let (apps, events) = apps(&dir);
        let data = dir.path().join("data");
        apps.open().unwrap();
        assert!(matches!(
            ask(&data, "AI app", &key(1)),
            Asked::Waiting { .. }
        ));
        let e = events.recv_timeout(WAIT).unwrap();
        assert_eq!(
            (e.kind, e.name.as_str(), e.code.len()),
            (GateEventKind::Request, "AI app", 4)
        );

        apps.answer(
            &e.id,
            Some(AppAllow {
                routes: true,
                position: false,
            }),
        )
        .unwrap();
        let listed = apps.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "AI app");
        assert!(listed[0].routes && !listed[0].position);
        assert_eq!(listed[0].last_used_ms, None);
    }

    #[test]
    fn a_refused_request_adds_nothing_and_a_shut_gate_answers_nothing() {
        let dir = TempDir::new().unwrap();
        let (apps, events) = apps(&dir);
        apps.open().unwrap();
        ask(&dir.path().join("data"), "AI app", &key(1));
        let e = events.recv_timeout(WAIT).unwrap();
        apps.answer(&e.id, None).unwrap();
        assert!(apps.list().unwrap().is_empty());
        apps.close();
        assert_eq!(
            ask(&dir.path().join("data"), "AI app", &key(2)),
            Asked::Shut
        );
        let err = apps.answer(&e.id, Some(OFF)).unwrap_err();
        assert_eq!(
            err.message,
            "Connecting has closed. Tap Connect an AI app again."
        );
        // The page takes this as "go back to the button".
        assert_eq!(err.kind, BridgeErrorKind::NotFound);
    }

    #[test]
    fn a_window_closed_by_hand_says_nothing_later() {
        let dir = TempDir::new().unwrap();
        let (apps, events) = apps(&dir);
        apps.open().unwrap();
        apps.open().unwrap();
        apps.close();
        apps.open().unwrap();
        // No "closed" from an earlier window reaches the new one.
        assert!(events.recv_timeout(Duration::from_millis(500)).is_err());
        assert!(matches!(
            ask(&dir.path().join("data"), "AI app", &key(1)),
            Asked::Waiting { .. }
        ));
        assert_eq!(
            events.recv_timeout(WAIT).unwrap().kind,
            GateEventKind::Request
        );
    }

    #[test]
    fn last_used_is_the_newest_look_up_and_removing_deletes_them() {
        let dir = TempDir::new().unwrap();
        let (apps, _events) = apps(&dir);
        let grant = Grants::at(&dir.path().join("data"))
            .add("AI app", &key(1).sha256(), Default::default())
            .unwrap();
        let own = dir.path().join("own");
        let at = Utc.timestamp_opt(1_800_000_000, 0).unwrap();
        add_look_up(
            &own,
            grant.id,
            LookUp {
                at,
                tool: "tides".into(),
                allowed: true,
            },
        )
        .unwrap();
        let id = grant.id.to_string();
        assert_eq!(
            apps.list().unwrap()[0].last_used_ms,
            Some(1_800_000_000_000)
        );

        let on = AppAllow {
            routes: true,
            position: true,
        };
        apps.set(&id, OFF, on).unwrap();
        let err = apps.set(&id, OFF, on).unwrap_err();
        assert_eq!(
            err.message,
            "These choices changed in another window. Look again, then change them."
        );

        apps.remove(&id).unwrap();
        assert!(apps.list().unwrap().is_empty());
        assert!(look_ups(&own, grant.id).is_empty());
    }

    /// An app of this computer keeps its key in the server's folder. It goes
    /// with the app, and no other app's does.
    #[test]
    fn removing_an_app_deletes_its_saved_key() {
        let dir = TempDir::new().unwrap();
        let (apps, _events) = apps(&dir);
        let own = dir.path().join("own");
        let grants = Grants::at(&dir.path().join("data"));
        let add = |name: &str, key: &AppKey| {
            grants
                .add(name, &key.sha256(), Default::default())
                .unwrap()
                .id
                .to_string()
        };
        let saved = AppKey::load_or_make(&own, "Desk AI").unwrap();
        let local = add("Desk AI", &saved);
        // A phone's app of the same name, its key not saved here.
        let phone = add("Desk AI", &key(9));
        apps.remove(&phone).unwrap();
        let again = AppKey::load_or_make(&own, "Desk AI").unwrap();
        assert_eq!(again.sha256(), saved.sha256());
        apps.remove(&local).unwrap();
        let made = AppKey::load_or_make(&own, "Desk AI").unwrap();
        assert_ne!(made.sha256(), saved.sha256());
    }

    #[test]
    fn a_damaged_list_says_nobody_is_let_in() {
        let dir = TempDir::new().unwrap();
        let (apps, _events) = apps(&dir);
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("data/connected_apps.json"), "rubbish").unwrap();
        let err = apps.list().unwrap_err();
        assert_eq!(
            err.message,
            "The list of apps can't be read, so nobody is let in."
        );
    }

    fn engine(dir: &TempDir, later_s: Arc<AtomicUsize>) -> Engine {
        let mut cfg = EngineConfig::new(dir.path().join("data"), vec![]);
        let start = Utc::now();
        cfg.clock = Some(Arc::new(move || {
            start + chrono::Duration::seconds(later_s.load(Ordering::SeqCst) as i64)
        }));
        cfg.no_tides = true;
        Engine::open(cfg).unwrap()
    }

    /// The gate has its own lock and knows nothing of the engine: it opens,
    /// answers and closes while the engine's `data` and `core` locks are held.
    #[test]
    fn gate_calls_take_no_engine_lock() {
        let dir = TempDir::new().unwrap();
        // `start_track` reads the clock with both locks held. After the pause
        // before it, the holder's next reading of the clock waits.
        let armed = Arc::new(AtomicBool::new(false));
        let (held_tx, held) = channel();
        let (release, released) = channel::<()>();
        let released = Mutex::new(released);
        let mut cfg = EngineConfig::new(dir.path().join("data"), vec![]);
        cfg.no_tides = true;
        let in_clock = armed.clone();
        cfg.clock = Some(Arc::new(move || {
            if thread::current().name() == Some("holder") && in_clock.swap(false, Ordering::SeqCst)
            {
                held_tx.send(()).unwrap();
                let _ = released.lock().unwrap().recv();
            }
            Utc::now()
        }));
        let engine = Arc::new(Engine::open(cfg).unwrap());
        assert!(engine.wait_for_data_open(WAIT));
        engine.set_start_track_pause(Some(Arc::new(move || {
            armed.store(true, Ordering::SeqCst);
        })));
        let holder = {
            let engine = engine.clone();
            thread::Builder::new()
                .name("holder".to_string())
                .spawn(move || engine.start_track("T").map(|_| ()))
                .unwrap()
        };
        held.recv_timeout(WAIT).unwrap();
        assert!(engine.core_held() && engine.data_lock_held());

        // On its own thread, so a gate that waited would fail, not hang.
        let (done_tx, done) = channel();
        let gate = thread::spawn(move || {
            let (apps, events) = apps(&dir);
            apps.open().unwrap();
            ask(&dir.path().join("data"), "AI app", &key(1));
            let e = events.recv_timeout(WAIT).unwrap();
            apps.answer(&e.id, Some(OFF)).unwrap();
            let id = apps.list().unwrap()[0].id.clone();
            let on = AppAllow {
                routes: true,
                position: false,
            };
            apps.set(&id, OFF, on).unwrap();
            apps.remove(&id).unwrap();
            apps.close();
            done_tx.send(()).unwrap();
        });
        let result = done.recv_timeout(Duration::from_secs(20));
        release.send(()).unwrap();
        holder.join().unwrap().unwrap();
        gate.join().unwrap();
        result.unwrap();
    }

    #[test]
    fn no_let_in_app_means_no_socket_and_no_thread() {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        let engine = Arc::new(engine(&dir, Arc::default()));
        let (apps, events) = apps(&dir);
        apps.attach(&engine);
        apps.sync();
        let socket = data.join("ai-open.sock");
        assert!(!apps.desk_open() && !socket.exists());

        // Allowing the first app starts the desk.
        apps.open().unwrap();
        ask(&data, "AI app", &key(1));
        let e = events.recv_timeout(WAIT).unwrap();
        apps.answer(&e.id, Some(OFF)).unwrap();
        assert!(apps.desk_open() && socket.exists());

        // Removing the last stops it.
        let id = apps.list().unwrap()[0].id.clone();
        apps.remove(&id).unwrap();
        assert!(!apps.desk_open() && !socket.exists());

        // So does a removal in another window, once the minder has looked.
        let grants = Grants::at(&data);
        let app = grants
            .add("B", &key(2).sha256(), Default::default())
            .unwrap();
        apps.sync();
        assert!(apps.desk_open());
        grants.remove(app.id).unwrap();
        apps.drafts_changed();
        let start = Instant::now();
        while apps.desk_open() {
            assert!(start.elapsed() < WAIT, "the desk stays");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!socket.exists());
    }

    #[test]
    fn approval_needs_the_app_and_for_following_routes() {
        let dir = TempDir::new().unwrap();
        let (apps, _events) = apps(&dir);
        let grants = Grants::at(&dir.path().join("data"));
        let app = grants
            .add("A", &key(1).sha256(), Default::default())
            .unwrap();
        apps.may_approve(app.id, Uuid::nil(), DraftKind::Route, None)
            .unwrap();
        let err = apps
            .may_approve(app.id, Uuid::nil(), DraftKind::StartRoute, None)
            .unwrap_err();
        assert_eq!(
            err.message,
            "That app may no longer use routes, so its proposal is gone."
        );
        grants.remove(app.id).unwrap();
        let err = apps
            .may_approve(app.id, Uuid::nil(), DraftKind::Marks, None)
            .unwrap_err();
        assert_eq!(
            err.message,
            "That app was removed, so its proposal is gone."
        );
        assert_eq!(err.kind, BridgeErrorKind::NotFound);
    }

    #[test]
    fn switched_off_an_app_on_another_device_can_approve_nothing() {
        let dir = TempDir::new().unwrap();
        let (apps, _events) = apps(&dir);
        let data = dir.path().join("data");
        let grants = Grants::at(&data);
        let here = grants
            .add("A", &key(1).sha256(), Default::default())
            .unwrap();
        let there = grants
            .add_vpn("Phone", &key(2).sha256(), Default::default())
            .unwrap();
        let switch = |on| save_switch(&data, &Switch { on, device: None }).unwrap();
        let off = "AI apps on other devices are switched off, \
                   so this proposal can't be approved.";

        // No switch file yet: off.
        let err = apps
            .may_approve(there.id, Uuid::nil(), DraftKind::Marks, None)
            .unwrap_err();
        assert_eq!(err.message, off);
        assert_eq!(err.kind, BridgeErrorKind::NotFound);
        switch(true);
        apps.may_approve(there.id, Uuid::nil(), DraftKind::Marks, None)
            .unwrap();
        switch(false);
        let err = apps
            .may_approve(there.id, Uuid::nil(), DraftKind::Marks, None)
            .unwrap_err();
        assert_eq!(err.message, off);
        apps.may_approve(here.id, Uuid::nil(), DraftKind::Marks, None)
            .unwrap();
        std::fs::write(data.join("vpn.json"), "rubbish").unwrap();
        assert!(
            apps.may_approve(there.id, Uuid::nil(), DraftKind::Marks, None)
                .is_err()
        );
    }

    #[test]
    fn a_start_that_keeps_failing_is_logged_once() {
        let mut last = None;
        assert!(super::linux::news(&mut last, "no room"));
        assert!(!super::linux::news(&mut last, "no room"));
        assert!(super::linux::news(&mut last, "no folder"));
        last = None;
        assert!(super::linux::news(&mut last, "no folder"));
    }

    fn at(east_m: f64) -> LatLon {
        LatLon {
            lat: 15.4,
            lon: 73.8 + east_m / (111_320.0 * 15.4_f64.to_radians().cos()),
        }
    }

    fn fix(pos: LatLon) -> PositionFix {
        PositionFix {
            pos,
            sog_kn: Some(1.0),
            cog_deg: None,
            accuracy_m: Some(5.0),
            time: Utc::now(),
            source: FixSource::Device,
        }
    }

    /// Run `act`; the event that `wanted` accepts must come within a second.
    fn soon(
        events: &Receiver<EngineEvent>,
        what: &str,
        act: impl FnOnce(),
        wanted: impl Fn(&EngineEvent) -> bool,
    ) {
        let start = Instant::now();
        act();
        loop {
            let left = Duration::from_secs(1).saturating_sub(start.elapsed());
            match events.recv_timeout(left) {
                Ok(e) if wanted(&e) => return,
                Ok(_) => {}
                Err(_) => panic!("{what} is late"),
            }
        }
    }

    #[test]
    fn alarm_on_time_with_a_flooding_caller() {
        let dir = TempDir::new().unwrap();
        let later_s = Arc::new(AtomicUsize::new(0));
        let engine = engine(&dir, later_s.clone());
        assert!(engine.wait_for_data_open(WAIT));
        engine.set_boat_gps(true).unwrap();
        engine.push_fix(fix(at(0.0)));
        engine.arm_anchor(Some(at(0.0)), 30.0).unwrap();
        let waypoint = |pos| Waypoint {
            id: Uuid::new_v4(),
            name: "W".to_string(),
            pos,
            sym: None,
            note: None,
            created: None,
            eta: None,
        };
        let route = Route {
            id: Uuid::new_v4(),
            name: "R".to_string(),
            points: vec![waypoint(at(1000.0)), waypoint(at(5000.0))],
        };
        engine.save_route(&route).unwrap();
        engine.activate_route(route.id).unwrap();

        let (apps, _requests) = apps(&dir);
        apps.open().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let asked = Arc::new(AtomicUsize::new(0));
        let callers: Vec<_> = (0..1000_u32)
            .map(|n| {
                let (stop, asked) = (stop.clone(), asked.clone());
                let data = dir.path().join("data");
                thread::Builder::new()
                    .stack_size(128 * 1024)
                    .spawn(move || {
                        let key = key((n % 251) as u8);
                        while !stop.load(Ordering::SeqCst) {
                            ask(&data, "Flood", &key);
                            asked.fetch_add(1, Ordering::SeqCst);
                        }
                    })
                    .unwrap()
            })
            .collect();
        while asked.load(Ordering::SeqCst) < 1000 {
            thread::yield_now();
        }

        let events = engine.subscribe();
        // Three fixes outside the circle over 5 s of the engine's clock.
        soon(
            &events,
            "anchor alarm",
            || {
                for _ in 0..3 {
                    later_s.fetch_add(3, Ordering::SeqCst);
                    engine.push_fix(fix(at(200.0)));
                }
            },
            |e| matches!(e, EngineEvent::Anchor(AnchorState::Dragging { .. })),
        );
        soon(
            &events,
            "route arrival",
            || engine.push_fix(fix(at(1000.0))),
            |e| matches!(e, EngineEvent::Follow(Some(s)) if s.next_index == 1),
        );
        soon(
            &events,
            "MOB",
            || {
                engine.mark_mob();
            },
            |e| matches!(e, EngineEvent::Mob(MobState::Active(_))),
        );

        stop.store(true, Ordering::SeqCst);
        apps.close();
        for caller in callers {
            caller.join().unwrap();
        }
    }
}
