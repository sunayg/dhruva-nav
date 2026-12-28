// SPDX-License-Identifier: GPL-3.0-or-later

//! Settings › Connected apps: the list of let-in AI apps and the gate. The
//! gate has its own lock and nothing here takes an engine lock, so no
//! alarm can wait on an AI app. Linux only: elsewhere every call fails.

#[cfg(target_os = "linux")]
pub(crate) use linux::ConnectedApps;
#[cfg(not(target_os = "linux"))]
pub(crate) use other::ConnectedApps;

pub(crate) const SUPPORTED: bool = cfg!(target_os = "linux");

#[cfg(target_os = "linux")]
mod linux {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{Receiver, channel};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::thread;

    use dhruva_ai_tools::gate::{Allow, GateError, Grants, own_dir};
    use dhruva_ai_tools::look_ups::{look_ups, remove_look_ups};
    use dhruva_ai_tools::pairing::{PairingEvent, Window};
    use uuid::Uuid;

    use crate::api::{
        AppAllow, BridgeError, BridgeErrorKind, ConnectedApp, GateEvent, GateEventKind,
    };

    const DAMAGED: &str = "The list of apps can't be read, so nobody is let in.";

    type Sink = Box<dyn FnMut(GateEvent) -> bool + Send>;

    /// Who hears the gate. An event from a window that is no longer the
    /// current one is dropped.
    #[derive(Default)]
    struct Watch {
        window: u64,
        sink: Option<Sink>,
    }

    pub(crate) struct ConnectedApps {
        data_dir: PathBuf,
        /// The MCP server's folder, for the look-ups.
        own_dir: Option<PathBuf>,
        window: Mutex<Option<Window>>,
        watch: Arc<Mutex<Watch>>,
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

    fn event(e: PairingEvent) -> GateEvent {
        match e {
            PairingEvent::Request { id, name, code } => GateEvent {
                kind: GateEventKind::Request,
                id: id.to_string(),
                name,
                code,
            },
            PairingEvent::Closed => GateEvent {
                kind: GateEventKind::Closed,
                id: String::new(),
                name: String::new(),
                code: String::new(),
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
                data_dir: data_dir.to_path_buf(),
                own_dir,
                window: Mutex::default(),
                watch: Arc::default(),
            }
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
            Ok(apps
                .into_iter()
                .map(|app| ConnectedApp {
                    last_used_ms: self.own_dir.as_deref().and_then(|own| {
                        look_ups(own, app.id)
                            .first()
                            .map(|l| l.at.timestamp_millis())
                    }),
                    id: app.id.to_string(),
                    name: app.name,
                    routes: app.allow.routes,
                    position: app.allow.position,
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
                .map_err(failed)
        }

        pub(crate) fn remove(&self, app: &str) -> Result<(), BridgeError> {
            let app = id(app)?;
            Grants::at(&self.data_dir).remove(app).map_err(failed)?;
            // The key no longer works; a look-ups file left behind is harmless.
            if let Some(own) = &self.own_dir {
                let _ = remove_look_ups(own, app);
            }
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
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod other {
    use std::path::Path;

    use crate::api::{AppAllow, BridgeError, BridgeErrorKind, ConnectedApp, GateEvent};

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

        pub(crate) fn remove(&self, _app: &str) -> Result<(), BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn open(&self) -> Result<(), BridgeError> {
            Err(unsupported())
        }

        pub(crate) fn close(&self) {}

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
    use dhruva_core::LatLon;
    use dhruva_engine::{
        AnchorState, Engine, EngineConfig, EngineEvent, FixSource, MobState, PositionFix, Route,
        Waypoint,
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
