// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The Wasmtime side: one engine for all plugins, a store per plugin, loading
//! (compile or reload, instantiate, `init`), running calls, and turning a trap
//! into a fault of the right kind.

use crate::caps;
use crate::linker::{API_VERSION, bindings};
use crate::store::{CallInfo, HostShared, Limiter, PluginShared, PluginState, lock};
use bindings::dhruva::plugin::types as w;
use dhruva_plugin_protocol::{
    self as p, Call, CallId, CallOutput, FaultKind, FromHost, Limits, Permission,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wasmtime::component::{Component, Linker, ResourceTable, Val};
use wasmtime::{Config, Engine, OptLevel, Store, Trap, UpdateDeadline};
use wasmtime_wasi::WasiCtx;

/// Longest `text` of a fault, a load failure or a call error.
const MAX_TEXT_CHARS: usize = 1000;
/// Native stack Wasmtime lets wasm use (spec §6.3).
const WASM_STACK_BYTES: usize = 1024 * 1024;
/// First `init` after install or update gets at least this long (spec §6.3).
const FIRST_INIT_MS: u32 = 10_000;
/// Quick calls with no limit given (never expected: the engine sends one).
const DEFAULT_QUICK_MS: u32 = 2000;

pub struct Runtime {
    pub engine: Engine,
    linker: Linker<PluginState>,
    pub host: Arc<HostShared>,
}

/// A loaded plugin: its store and the typed guest.
pub struct Instance {
    store: Store<PluginState>,
    guest: bindings::Plugin,
    /// `time-guest.on-time-event`, if the component exports it. It is found
    /// by name when the component is loaded: the host's world (`plugin`)
    /// does not list it, so a component without it still links.
    time: Option<wasmtime::component::Func>,
    /// `forecast-guest.on-forecast-event`, found the same way.
    forecast: Option<wasmtime::component::Func>,
}

/// The name of the optional export: the interface in this host's package
/// version ([`API_VERSION`]).
fn time_guest_name() -> String {
    format!("dhruva:plugin/time-guest@{API_VERSION}")
}

/// The other optional export.
fn forecast_guest_name() -> String {
    format!("dhruva:plugin/forecast-guest@{API_VERSION}")
}

/// A plugin the host knows about. The instance is `None` while loading and
/// after a fault.
pub struct PluginEntry {
    pub shared: Arc<PluginShared>,
    pub inst: Mutex<Option<Instance>>,
    pub limits: Limits,
}

/// What `Load` carried.
pub struct LoadArgs {
    pub wasm: Vec<u8>,
    pub compiled: Option<Vec<u8>>,
    pub first_run: bool,
    pub settings_json: String,
    pub permissions: Vec<Permission>,
}

/// The words a person sees when a plugin was built for another version of
/// the `dhruva:plugin` interface than this host provides.
pub const REBUILD_TEXT: &str = "Rebuild this plugin for this Dhruva";

/// Interfaces of the plugin world that are reserved (`@unstable`) and that
/// the host does not provide yet. A plugin that imports one comes from the
/// future, not from the past: rebuilding it does not help, so its refusal
/// keeps the plain text that names the import.
const RESERVED_INTERFACES: &[&str] = &["drafts-later"];

/// Does a link error say the component imports (or exports) an interface of
/// the `dhruva:plugin` package that this host does not offer in that form: an
/// interface version it lacks (`dhruva:plugin/log@0.0.9`), or an interface
/// or function of the world that is not there? Wasmtime names the culprit in
/// the error, in backticks.
fn built_for_another_interface(error_text: &str) -> bool {
    const PREFIX: &str = "dhruva:plugin/";
    let mut rest = error_text;
    while let Some(i) = rest.find(PREFIX) {
        rest = &rest[i + PREFIX.len()..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        if !name.is_empty() && !RESERVED_INTERFACES.contains(&name.as_str()) {
            return true;
        }
    }
    false
}

/// Why a load failed. Only a run-time failure of `init` is a fault of the
/// plugin; the rest (not a component, a missing import) is plain.
enum LoadError {
    Plain(String),
    Fault(FaultKind, String),
}

impl Runtime {
    pub fn new(host: Arc<HostShared>) -> wasmtime::Result<Runtime> {
        let mut cfg = Config::new();
        cfg.epoch_interruption(true);
        cfg.cranelift_opt_level(OptLevel::Speed);
        cfg.max_wasm_stack(WASM_STACK_BYTES);
        cfg.wasm_component_model(true);
        // Short trap messages: the text goes to the engine's log and the UI.
        cfg.wasm_backtrace_max_frames(None);
        let engine = Engine::new(&cfg)?;
        let linker = crate::linker::build_linker(&engine)?;
        Ok(Runtime {
            engine,
            linker,
            host,
        })
    }

    /// The memory cap of one plugin's store: what the engine asked for,
    /// never more than this platform allows.
    fn memory_cap(&self, entry: &PluginEntry) -> u64 {
        entry
            .limits
            .memory_bytes
            .min(self.host.max_plugin_memory_bytes)
    }

    // ------------------------------------------------------------ load

    /// Compile (or reload), instantiate and run `init`; tell the engine.
    pub fn load(&self, entry: &PluginEntry, args: LoadArgs, claim: &AtomicBool) {
        let id = entry.shared.id.clone();
        match self.try_load(entry, args) {
            Ok((offers, compiled)) => {
                if entry.shared.is_dead() || self.host.is_closing() {
                    *lock(&entry.inst) = None;
                    return;
                }
                if claim.swap(true, Ordering::SeqCst) {
                    return;
                }
                self.host.out.send(caps::fit_loaded(FromHost::Loaded {
                    plugin: id,
                    offers,
                    compiled,
                }));
            }
            Err(e) => {
                *lock(&entry.inst) = None;
                if entry.shared.is_dead() || self.host.is_closing() {
                    return;
                }
                // The watchdog may have answered for this load already.
                if claim.swap(true, Ordering::SeqCst) {
                    return;
                }
                let text = match e {
                    LoadError::Plain(t) => t,
                    LoadError::Fault(kind, t) => {
                        self.host.out.send(FromHost::Fault {
                            plugin: id.clone(),
                            kind,
                            text: t.clone(),
                        });
                        t
                    }
                };
                self.host
                    .out
                    .send(FromHost::LoadFailed { plugin: id, text });
            }
        }
    }

    fn try_load(
        &self,
        entry: &PluginEntry,
        args: LoadArgs,
    ) -> Result<(p::Offers, Option<Vec<u8>>), LoadError> {
        let plain = |what: &str, e: wasmtime::Error| {
            LoadError::Plain(caps::truncate_chars(
                &format!("{what}: {e:#}"),
                MAX_TEXT_CHARS,
            ))
        };
        // What the engine asks for, never more than this platform allows:
        // the same `StoreLimits` on Linux (1 GiB) and Android (512 MiB).
        let cap = self.memory_cap(entry);
        let (component, fresh) = self.component_for(&args.wasm, args.compiled.as_deref())?;

        let mut wasi = WasiCtx::builder();
        wasi.allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false);
        // No folder is opened for the plugin: the host holds no file handle
        // (spec §10.3). The plugin's own files go through the `storage`
        // interface, served by the engine. WASI's filesystem is still linked
        // (the guest's `std` imports it) but has no root, so `std::fs` finds
        // nothing and fails with an error, not a trap.
        let state = PluginState {
            host: self.host.clone(),
            shared: entry.shared.clone(),
            limiter: Limiter::new(cap),
            call: CallInfo::default(),
            wasi: wasi.build(),
            table: ResourceTable::new(),
            fetches: Vec::new(),
            next_fetch: 0,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|s| &mut s.limiter);
        store.epoch_deadline_callback(|ctx| {
            ctx.data().check_alive()?;
            Ok(UpdateDeadline::Continue(1))
        });

        // Instantiating and `init` share the init deadline.
        let init_ms = if args.first_run {
            entry.limits.init_ms.max(FIRST_INIT_MS)
        } else {
            entry.limits.init_ms
        };
        begin_call(
            &mut store,
            &self.host,
            Some(Duration::from_millis(u64::from(init_ms))),
            None,
        );
        // Whatever way this function ends, the window closes: a failed load
        // must not leave the watchdog a deadline that has long passed.
        let _window = ExecWindow(entry.shared.clone());

        let finish = |store: &Store<PluginState>, e: wasmtime::Error| {
            let (kind, text) = classify(&e, store.data().limiter.hit, cap);
            LoadError::Fault(kind, text)
        };

        // Linking first: a missing or mismatched import is a packaging error,
        // not a crash of the plugin.
        let pre = self
            .linker
            .instantiate_pre(&component)
            .and_then(bindings::PluginPre::new)
            .map_err(|e| {
                if built_for_another_interface(&format!("{e:#}")) {
                    // Built for another interface version: the person can
                    // act on this (get a newer build); never a fault.
                    LoadError::Plain(REBUILD_TEXT.to_string())
                } else {
                    plain("the plugin does not fit the host", e)
                }
            })?;
        let instance = pre
            .instance_pre()
            .instantiate(&mut store)
            .map_err(|e| finish(&store, e))?;
        // This only looks the exports up and checks their types: no code of
        // the plugin runs. An error means it was built when a type of the
        // API was another (possible under one version before the freeze), so
        // it is not a crash.
        let guest = bindings::Plugin::new(&mut store, &instance)
            .map_err(|_| LoadError::Plain(REBUILD_TEXT.to_string()))?;
        let time = instance
            .get_export_index(&mut store, None, &time_guest_name())
            .and_then(|i| instance.get_export_index(&mut store, Some(&i), "on-time-event"))
            .and_then(|i| instance.get_func(&mut store, i));
        let forecast = instance
            .get_export_index(&mut store, None, &forecast_guest_name())
            .and_then(|i| instance.get_export_index(&mut store, Some(&i), "on-forecast-event"))
            .and_then(|i| instance.get_func(&mut store, i));
        // `init` may ask already.
        entry.shared.set_forecast_guest(forecast.is_some());
        let ctx = w::InitContext {
            api_version: API_VERSION.to_string(),
            settings_json: args.settings_json,
            permissions: args.permissions.into_iter().map(Into::into).collect(),
        };
        let offers = guest
            .dhruva_plugin_guest()
            .call_init(&mut store, &ctx)
            .map_err(|e| finish(&store, e))?
            .map_err(|text| {
                LoadError::Plain(caps::truncate_chars(
                    &format!("the plugin's init failed: {text}"),
                    MAX_TEXT_CHARS,
                ))
            })?;
        end_call(&mut store);
        let offers: p::Offers = offers.into();
        caps::check_offers(&offers).map_err(LoadError::Plain)?;
        // The two kinds that arrive as `on-time-event` need the export:
        // naming it now is better than a plugin that never hears.
        let wants_time = offers
            .wants
            .iter()
            .any(|k| matches!(k, p::EventKind::ChartTime | p::EventKind::FieldsChanged));
        if wants_time && time.is_none() {
            return Err(LoadError::Plain(
                "this plugin asks for chart-time or fields-changed events but does not export \
                 time-guest (build it with a newer SDK)"
                    .to_string(),
            ));
        }
        if offers.wants.contains(&p::EventKind::ForecastAsked) && forecast.is_none() {
            return Err(LoadError::Plain(
                "this plugin asks for forecast-asked events but does not export forecast-guest \
                 (build it with a newer SDK)"
                    .to_string(),
            ));
        }
        *lock(&entry.inst) = Some(Instance {
            store,
            guest,
            time,
            forecast,
        });
        Ok((offers, fresh))
    }

    /// The component: from the compiled bytes if they load, else compiled
    /// now (and then the new bytes are returned to keep).
    fn component_for(
        &self,
        wasm: &[u8],
        compiled: Option<&[u8]>,
    ) -> Result<(Component, Option<Vec<u8>>), LoadError> {
        if let Some(bytes) = compiled {
            // SAFETY: the bytes come from the engine, which keeps them with a
            // check value only it can make and hands them back only if the
            // check holds (spec §6.3); Wasmtime also refuses bytes made by
            // another version, another CPU or other settings. They are passed
            // as bytes, never as a file mapping.
            if let Ok(c) = unsafe { Component::deserialize(&self.engine, bytes) } {
                return Ok((c, None));
            }
        }
        if let Some(h) = &self.host.compile_hook {
            (h.0)();
        }
        let c = Component::new(&self.engine, wasm).map_err(|e| {
            LoadError::Plain(caps::truncate_chars(
                &format!("cannot compile the plugin: {e:#}"),
                MAX_TEXT_CHARS,
            ))
        })?;
        let bytes = c
            .serialize()
            .map_err(|e| LoadError::Plain(format!("cannot keep the compiled plugin: {e:#}")))?;
        Ok((c, Some(bytes)))
    }

    // ------------------------------------------------------------ calls

    /// Run one call to its end and tell the engine how it went.
    pub fn run_call(&self, entry: &PluginEntry, id: CallId, call: Call, claim: &AtomicBool) {
        let out = &self.host.out;
        // Whoever answers first claims the call: this worker, or the
        // watchdog if it gave up on the worker. The other stays silent.
        let done = |result: Result<CallOutput, String>| {
            if !claim.swap(true, Ordering::SeqCst) {
                out.send(FromHost::CallDone { id, result });
            }
        };
        if entry.shared.is_dead() || self.host.is_closing() {
            return done(Err("the plugin was unloaded".into()));
        }
        let mut guard = lock(&entry.inst);
        let Some(inst) = guard.as_mut() else {
            return done(Err("the plugin is not running".into()));
        };
        let quick_ms = if entry.limits.quick_ms == 0 {
            DEFAULT_QUICK_MS
        } else {
            entry.limits.quick_ms
        };
        let quick = Some(Duration::from_millis(u64::from(quick_ms)));
        let Instance {
            store,
            guest,
            time,
            forecast,
        } = inst;
        let g = guest.dhruva_plugin_guest();

        let result: wasmtime::Result<Result<CallOutput, String>> = match call {
            Call::Init => Ok(Err("init runs when the plugin is loaded".into())),
            Call::Event(e) => {
                begin_call(store, &self.host, quick, None);
                g.call_on_event(&mut *store, &e.into())
                    .map(|()| Ok(CallOutput::Done))
            }
            Call::TimeEvent(e) => match time {
                Some(f) => {
                    begin_call(store, &self.host, quick, None);
                    f.call(&mut *store, &[time_val(&e)], &mut [])
                        .map(|()| Ok(CallOutput::Done))
                }
                None => Ok(Err("the plugin does not export time-guest".into())),
            },
            Call::ForecastEvent(e) => match forecast {
                Some(f) => {
                    begin_call(store, &self.host, quick, None);
                    f.call(&mut *store, &[forecast_val(&e)], &mut [])
                        .map(|()| Ok(CallOutput::Done))
                }
                None => Ok(Err("the plugin does not export forecast-guest".into())),
            },
            Call::Ui {
                panel,
                node,
                action,
            } => {
                begin_call(store, &self.host, quick, None);
                g.call_on_ui(&mut *store, &panel, &node, &action.into())
                    .map(|()| Ok(CallOutput::Done))
            }
            Call::Command { name, args } => {
                begin_call(store, &self.host, quick, None);
                let args = args
                    .into_iter()
                    .map(|(n, v)| (n, v.into()))
                    .collect::<Vec<_>>();
                g.call_run_command(&mut *store, &name, &args)
                    .map(|r| r.map(|v| CallOutput::Value(v.into())))
            }
            Call::Job { job, name, args } => {
                begin_call(store, &self.host, None, Some(job));
                entry.shared.job_started(job, self.host.clock.now());
                let args = args
                    .into_iter()
                    .map(|(n, v)| (n, v.into()))
                    .collect::<Vec<_>>();
                let r = g
                    .call_run_job(&mut *store, job, &name, &args)
                    .map(|r| r.map(|v| CallOutput::Value(v.into())));
                entry.shared.job_ended();
                r
            }
        };
        end_call(store);

        match result {
            Ok(r) => done(bound_result(r)),
            Err(e) => {
                let (kind, text) = classify(&e, store.data().limiter.hit, self.memory_cap(entry));
                // The store is dropped: the plugin is stopped for good.
                *guard = None;
                drop(guard);
                // One claim for the fault and the answer together.
                if claim.swap(true, Ordering::SeqCst) {
                    return;
                }
                if !(entry.shared.is_dead() || self.host.is_closing()) {
                    out.send(FromHost::Fault {
                        plugin: entry.shared.id.clone(),
                        kind,
                        text: text.clone(),
                    });
                }
                out.send(FromHost::CallDone {
                    id,
                    result: Err(text),
                });
            }
        }
    }
}

/// Closes the plugin's execution window when dropped.
struct ExecWindow(Arc<PluginShared>);

impl Drop for ExecWindow {
    fn drop(&mut self) {
        self.0.end_exec();
    }
}

/// Mark the start of a call: its deadline counts from now.
fn begin_call(
    store: &mut Store<PluginState>,
    host: &HostShared,
    limit: Option<Duration>,
    job: Option<u64>,
) {
    let deadline = limit.map(|l| host.clock.now() + l);
    let data = store.data_mut();
    data.limiter.hit = false;
    data.call = CallInfo { deadline, job };
    data.shared.begin_exec(host.clock.now(), deadline);
    // The callback runs at every tick from here on and decides.
    store.set_epoch_deadline(1);
}

fn end_call(store: &mut Store<PluginState>) {
    store.data().shared.end_exec();
    let data = store.data_mut();
    data.call = CallInfo::default();
    // A fetch nobody was given ends with its job: its answer is ignored.
    for f in data.fetches.drain(..) {
        data.host.forget(f.req);
    }
}

/// A call result that fits in a frame; a longer text is cut, a value too
/// large to send is an error.
fn bound_result(r: Result<CallOutput, String>) -> Result<CallOutput, String> {
    match r {
        Err(t) => Err(caps::truncate_chars(&t, MAX_TEXT_CHARS)),
        Ok(CallOutput::Value(v)) => {
            let size = postcard::experimental::serialized_size(&v).unwrap_or(usize::MAX);
            if size > caps::MAX_REQUEST_BYTES {
                Err("the result is too large".to_string())
            } else {
                Ok(CallOutput::Value(v))
            }
        }
        Ok(CallOutput::Done) => Ok(CallOutput::Done),
    }
}

/// Name a failed call. A call stopped by the epoch deadline is `Deadline`,
/// call stack exhaustion `StackOverflow`; any other trap while the plugin hit
/// its memory cap is `OutOfMemory`; everything else is `Trap`.
fn classify(e: &wasmtime::Error, hit_memory_cap: bool, cap_bytes: u64) -> (FaultKind, String) {
    let (kind, head) = match e.downcast_ref::<Trap>() {
        Some(Trap::Interrupt) => (FaultKind::Deadline, "did not answer in time".to_string()),
        Some(Trap::StackOverflow) => (FaultKind::StackOverflow, "ran out of stack".to_string()),
        _ if hit_memory_cap => (
            FaultKind::OutOfMemory,
            format!(
                "ran out of memory (limit {} MiB)",
                cap_bytes / (1024 * 1024)
            ),
        ),
        _ => (FaultKind::Trap, "crashed".to_string()),
    };
    let detail = format!("{e}");
    let first = detail.lines().next().unwrap_or("");
    let text = if first.is_empty() || kind == FaultKind::Deadline {
        head
    } else {
        format!("{head}: {first}")
    };
    (kind, caps::truncate_chars(&text, MAX_TEXT_CHARS))
}

/// A `time-event` as a dynamic value (the host's world has no typed binding
/// for the optional export).
fn time_val(e: &p::TimeEvent) -> Val {
    let case =
        |name: &str, payload: Option<Val>| Val::Variant(name.to_string(), payload.map(Box::new));
    match e {
        p::TimeEvent::ChartTimeChanged(ms) => case("chart-time-changed", Some(Val::S64(*ms))),
        p::TimeEvent::ChartTimeNow => case("chart-time-now", None),
        p::TimeEvent::FieldDropped(id) => case("field-dropped", Some(Val::String(id.clone()))),
        p::TimeEvent::FieldReplaced(id) => case("field-replaced", Some(Val::String(id.clone()))),
        p::TimeEvent::FieldsChanged => case("fields-changed", None),
    }
}

/// A `forecast-event` as a dynamic value, as [`time_val`].
fn forecast_val(e: &p::ForecastEvent) -> Val {
    let case =
        |name: &str, payload: Option<Val>| Val::Variant(name.to_string(), payload.map(Box::new));
    let record = |fields: Vec<(&str, Val)>| {
        Val::Record(
            fields
                .into_iter()
                .map(|(n, v)| (n.to_string(), v))
                .collect(),
        )
    };
    let text = |s: &String| Val::String(s.clone());
    match e {
        p::ForecastEvent::Asked { ask, want } => {
            let a = &want.area;
            let area = record(vec![
                ("south-deg", Val::Float64(a.south_deg)),
                ("west-deg", Val::Float64(a.west_deg)),
                ("north-deg", Val::Float64(a.north_deg)),
                ("east-deg", Val::Float64(a.east_deg)),
            ]);
            let quantities = want
                .quantities
                .iter()
                .map(|q| Val::Enum(quantity_name(*q).to_string()))
                .collect();
            let want = record(vec![
                ("area", area),
                ("from-ms", Val::S64(want.from_ms)),
                ("to-ms", Val::S64(want.to_ms)),
                ("quantities", Val::List(quantities)),
            ]);
            case("asked", Some(Val::Tuple(vec![Val::U64(*ask), want])))
        }
        p::ForecastEvent::Offers {
            ask,
            metered,
            unanswered,
            offers,
        } => {
            let offers = offers
                .iter()
                .map(|o| {
                    record(vec![
                        ("id", text(&o.id)),
                        ("title", text(&o.title)),
                        ("about", text(&o.about)),
                        ("ends-ms", Val::S64(o.ends_ms)),
                        ("size-bytes", Val::U64(o.size_bytes)),
                        ("supplier", text(&o.supplier)),
                    ])
                })
                .collect();
            let info = record(vec![
                ("ask", Val::U64(*ask)),
                ("metered", Val::Bool(*metered)),
                ("unanswered", Val::U32(*unanswered)),
                ("offers", Val::List(offers)),
            ]);
            case("offers", Some(info))
        }
        p::ForecastEvent::Progress { fraction, text: t } => {
            let fraction = Val::Option(fraction.map(|f| Box::new(Val::Float32(f))));
            case("progress", Some(Val::Tuple(vec![fraction, text(t)])))
        }
        p::ForecastEvent::Done => case("done", None),
        p::ForecastEvent::Stopped => case("stopped", None),
        p::ForecastEvent::Failed(t) => case("failed", Some(text(t))),
    }
}

/// The case of `field-quantity`.
fn quantity_name(q: p::FieldQuantity) -> &'static str {
    use p::FieldQuantity as Q;
    match q {
        Q::WindMps => "wind-mps",
        Q::GustMps => "gust-mps",
        Q::PressureMslPa => "pressure-msl-pa",
        Q::CurrentMps => "current-mps",
        Q::WaveHeightM => "wave-height-m",
        Q::WaveDirMeanFromDeg => "wave-dir-mean-from-deg",
        Q::WaveDirPeakFromDeg => "wave-dir-peak-from-deg",
        Q::WavePeriodMeanS => "wave-period-mean-s",
        Q::WavePeriodPeakS => "wave-period-peak-s",
        Q::WindWaveHeightM => "wind-wave-height-m",
        Q::WindWaveDirFromDeg => "wind-wave-dir-from-deg",
        Q::WindWavePeriodS => "wind-wave-period-s",
        Q::SwellHeightM => "swell-height-m",
        Q::SwellDirFromDeg => "swell-dir-from-deg",
        Q::SwellPeriodS => "swell-period-s",
        Q::RainRateKgM2S => "rain-rate-kg-m2-s",
        Q::AirTemperatureK => "air-temperature-k",
        Q::SeaTemperatureK => "sea-temperature-k",
        Q::CapeJKg => "cape-j-kg",
        Q::CloudCoverPct => "cloud-cover-pct",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Outbox;

    /// A failed load must not leave the plugin with an open execution
    /// window: the watchdog would judge a later, healthy call by the dead
    /// init's deadline.
    #[test]
    fn a_failed_load_closes_the_execution_window() {
        let closing = Arc::new(AtomicBool::new(false));
        let (out, _rx) = Outbox::new(closing.clone());
        let host = Arc::new(HostShared::new(
            out,
            closing,
            None,
            None,
            Duration::from_millis(100),
        ));
        let rt = Runtime::new(host).expect("runtime");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/plugins/trap-init.wasm"
        );
        let wasm = std::fs::read(path).expect("scripts/build-plugins.sh has run");
        let entry = PluginEntry {
            shared: Arc::new(PluginShared::new(
                dhruva_plugin_protocol::PluginId("org.test.trap".into()),
                "{}".into(),
            )),
            inst: Mutex::new(None),
            limits: Limits {
                memory_bytes: 128 << 20,
                init_ms: 50,
                quick_ms: 50,
                storage_bytes: 0,
            },
        };
        let args = LoadArgs {
            wasm,
            compiled: None,
            first_run: false,
            settings_json: "{}".into(),
            permissions: vec![],
        };
        assert!(rt.try_load(&entry, args).is_err(), "init traps");
        assert_eq!(
            entry.shared.stuck_after(Duration::ZERO),
            None,
            "no code is running, so nothing can be stuck"
        );
    }

    #[test]
    fn other_interface_versions_and_functions_say_rebuild() {
        for t in [
            "component imports instance `dhruva:plugin/log@0.0.9`, but a matching implementation was not found in the linker",
            "component imports instance `dhruva:plugin/nav@0.2.0`, but a matching implementation was not found in the linker: instance export `read-fix-v2` has the wrong type",
            "no exported instance named `dhruva:plugin/guest@0.2.0`",
        ] {
            assert!(built_for_another_interface(t), "{t}");
        }
    }

    #[test]
    fn reserved_and_other_link_errors_keep_their_own_text() {
        for t in [
            "component imports instance `dhruva:plugin/drafts-later@0.2.0`, but a matching implementation was not found",
            "component imports instance `wasi:sockets/tcp@0.2.0`, but a matching implementation was not found",
            "something else",
        ] {
            assert!(!built_for_another_interface(t), "{t}");
        }
    }
}
