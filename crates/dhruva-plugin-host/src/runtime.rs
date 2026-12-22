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
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{Config, Engine, OptLevel, Store, Trap, UpdateDeadline};
use wasmtime_wasi::{FsPerms, WasiCtx};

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
    pub data_dir: Option<OwnedFd>,
}

/// Why a load failed. Only a run-time failure of `init` is a fault of the
/// plugin; the rest (not a component, a missing import) is plain.
enum LoadError {
    Plain(String),
    Fault(FaultKind, String),
}

/// The Wasmtime configuration of the host; `pulley` selects the interpreter.
fn base_config(pulley: bool) -> wasmtime::Result<Config> {
    let mut cfg = Config::new();
    cfg.epoch_interruption(true);
    cfg.cranelift_opt_level(OptLevel::Speed);
    cfg.max_wasm_stack(WASM_STACK_BYTES);
    cfg.wasm_component_model(true);
    // Short trap messages: the text goes to the engine's log and the UI.
    cfg.wasm_backtrace_max_frames(None);
    if pulley {
        cfg.target("pulley64")?;
    }
    Ok(cfg)
}

/// `(module (func (export "f") (result i32) i32.const 42))`
const PROBE_WASM: &[u8] = &[
    0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, // header
    1, 5, 1, 0x60, 0, 1, 0x7f, // type
    3, 2, 1, 0, // function
    7, 5, 1, 1, b'f', 0, 0, // export
    10, 6, 1, 4, 0, 0x41, 42, 0x0b, // code
];

/// Can Cranelift make code and run it here?
fn probe_jit() -> wasmtime::Result<()> {
    let engine = Engine::new(&base_config(false)?)?;
    let module = wasmtime::Module::new(&engine, PROBE_WASM)?;
    let mut store = Store::new(&engine, ());
    store.set_epoch_deadline(1_000_000);
    let inst = wasmtime::Instance::new(&mut store, &module, &[])?;
    let f = inst.get_typed_func::<(), i32>(&mut store, "f")?;
    let v = f.call(&mut store, ())?;
    if v == 42 {
        Ok(())
    } else {
        Err(wasmtime::Error::msg(format!("probe returned {v}")))
    }
}

/// SPIKE: tell the app which engine runs, through an environment variable the
/// service reads with `Os.getenv` (no JNI strings needed).
fn report_engine(pulley: bool, forced: bool, cranelift_ok: bool, probe_error: &str) {
    let err: String = probe_error
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .filter(|c| *c != '"' && *c != '\\')
        .take(300)
        .collect();
    let kind = match (pulley, forced) {
        (false, _) => "cranelift",
        (true, true) => "pulley_forced",
        (true, false) => "pulley_fallback",
    };
    let json = format!(
        "{{\"engine\":\"{kind}\",\"cranelift_ok\":{cranelift_ok},\"probe_error\":\"{err}\"}}"
    );
    if let (Ok(k), Ok(v)) = (
        std::ffi::CString::new("SPIKE_ENGINE"),
        std::ffi::CString::new(json),
    ) {
        // SAFETY: valid C strings; read only by the spike service.
        unsafe {
            libc::setenv(k.as_ptr(), v.as_ptr(), 1);
        }
    }
}

impl Runtime {
    pub fn new(host: Arc<HostShared>, force_pulley: bool) -> wasmtime::Result<Runtime> {
        // SPIKE: some Android kernels (API 26 images) refuse the call Wasmtime
        // makes to publish JIT code (`membarrier` SYNC_CORE gives ENOSYS).
        // Probe once; if Cranelift cannot make code executable, use Pulley.
        let mut use_pulley = force_pulley;
        let mut cranelift_ok = true;
        let mut probe_error = String::new();
        if !force_pulley {
            if let Err(e) = probe_jit() {
                cranelift_ok = false;
                use_pulley = true;
                probe_error = format!("{e:#}");
            }
        }
        report_engine(use_pulley, force_pulley, cranelift_ok, &probe_error);
        let engine = Engine::new(&base_config(use_pulley)?)?;
        let linker = crate::linker::build_linker(&engine)?;
        Ok(Runtime {
            engine,
            linker,
            host,
        })
    }

    // ------------------------------------------------------------ load

    /// Compile (or reload), instantiate and run `init`; tell the engine.
    pub fn load(&self, entry: &PluginEntry, args: LoadArgs) {
        let id = entry.shared.id.clone();
        match self.try_load(entry, args) {
            Ok((offers, compiled)) => {
                if entry.shared.is_dead() || self.host.is_closing() {
                    *lock(&entry.inst) = None;
                    return;
                }
                self.host.out.send(FromHost::Loaded {
                    plugin: id,
                    offers,
                    compiled,
                });
            }
            Err(e) => {
                *lock(&entry.inst) = None;
                if entry.shared.is_dead() || self.host.is_closing() {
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
        let (component, fresh) = self.component_for(&args.wasm, args.compiled.as_deref())?;

        let mut wasi = WasiCtx::builder();
        wasi.allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false);
        if let Some(fd) = &args.data_dir {
            // The engine opened the folder and gave us the handle; the plugin
            // sees only that folder, as the root of its file system.
            wasi.preopened_dir(
                format!("/proc/self/fd/{}", fd.as_raw_fd()),
                "/",
                FsPerms::ReadWrite,
            )
            .map_err(|e| plain("cannot open the data folder", e))?;
        }
        let state = PluginState {
            host: self.host.clone(),
            shared: entry.shared.clone(),
            limiter: Limiter::new(entry.limits.memory_bytes),
            call: CallInfo::default(),
            wasi: wasi.build(),
            table: ResourceTable::new(),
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

        let finish = |store: &Store<PluginState>, e: wasmtime::Error| {
            let (kind, text) = classify(&e, store.data().limiter.hit, entry.limits.memory_bytes);
            LoadError::Fault(kind, text)
        };

        // Linking first: a missing or mismatched import is a packaging error,
        // not a crash of the plugin.
        let pre = self
            .linker
            .instantiate_pre(&component)
            .and_then(bindings::PluginPre::new)
            .map_err(|e| plain("the plugin does not fit the host", e))?;
        let guest = pre.instantiate(&mut store).map_err(|e| finish(&store, e))?;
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
        *lock(&entry.inst) = Some(Instance { store, guest });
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
        let c = Component::new(&self.engine, wasm).map_err(|e| {
            LoadError::Plain(caps::truncate_chars(
                &format!("cannot compile the plugin: {e:#}"),
                MAX_TEXT_CHARS,
            ))
        })?;
        let bytes = c
            .serialize()
            .map_err(|e| LoadError::Plain(format!("cannot keep the compiled plugin: {e:#}")))?;
        // SPIKE finding: a compiled 10 MB component is ~27 MB, over the 16 MiB
        // frame cap, and the writer drops such a frame silently. Keep nothing
        // rather than lose the whole `Loaded`.
        if bytes.len() > 15 * 1024 * 1024 {
            return Ok((c, None));
        }
        Ok((c, Some(bytes)))
    }

    // ------------------------------------------------------------ calls

    /// Run one call to its end and tell the engine how it went.
    pub fn run_call(&self, entry: &PluginEntry, id: CallId, call: Call) {
        let out = &self.host.out;
        let done = |result: Result<CallOutput, String>| {
            out.send(FromHost::CallDone { id, result });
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
        let Instance { store, guest } = inst;
        let g = guest.dhruva_plugin_guest();

        let result: wasmtime::Result<Result<CallOutput, String>> = match call {
            Call::Init => Ok(Err("init runs when the plugin is loaded".into())),
            Call::Event(e) => {
                begin_call(store, &self.host, quick, None);
                g.call_on_event(&mut *store, &e.into())
                    .map(|()| Ok(CallOutput::Done))
            }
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
                let (kind, text) =
                    classify(&e, store.data().limiter.hit, entry.limits.memory_bytes);
                // The store is dropped: the plugin is stopped for good.
                *guard = None;
                drop(guard);
                if !(entry.shared.is_dead() || self.host.is_closing()) {
                    out.send(FromHost::Fault {
                        plugin: entry.shared.id.clone(),
                        kind,
                        text: text.clone(),
                    });
                }
                done(Err(text));
            }
        }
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
    // The callback runs at every tick from here on and decides.
    store.set_epoch_deadline(1);
}

fn end_call(store: &mut Store<PluginState>) {
    store.data_mut().call = CallInfo::default();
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
