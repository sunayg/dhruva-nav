// SPDX-License-Identifier: GPL-3.0-or-later

//! Starting the plugin host on Android (spec 6.2).
//!
//! The host is an isolated Android service (`PluginHostService`), started
//! and bound by the Kotlin shim `PluginHostShim`. This launcher calls the
//! shim through JNI: `launch(kind): Int` gives the app's end of the socket
//! as a file descriptor, `kill(kind)` ends the host, `exitReason(kind): Int`
//! says why it ended, `probeJit(): String?` asks whether the phone can run
//! generated code at all.
//!
//! Every call runs on the engine's plugin supervisor thread, never on an
//! alarm or chart path (those never wait for plugins). Nothing here panics:
//! a JNI error, or a Java exception, becomes an `Err`/`Unknown`.
//!
//! The module is compiled on every platform so it is checked everywhere;
//! only `api.rs` on Android uses it.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::io;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::OnceLock;

use dhruva_engine::plugins::{ExitReason, HostConn, HostKind, HostLauncher, HostMemory};
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};

/// The Java VM and the shim class, kept by `PluginHostShim.nativeInit()`.
/// (Engine threads are not Java threads: `FindClass` from them would use
/// the system class loader and not see the app's classes.)
struct Glue {
    vm: JavaVM,
    shim: GlobalRef,
}

static GLUE: OnceLock<Glue> = OnceLock::new();

/// `PluginHostShim.nativeInit()`, called by `DhruvaApplication` after it
/// loaded this library with `System.loadLibrary`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_dhruvanav_dhruva_plugins_PluginHostShim_nativeInit(
    env: JNIEnv,
    class: JClass,
) {
    if let (Ok(vm), Ok(shim)) = (env.get_java_vm(), env.new_global_ref(&class)) {
        let _ = GLUE.set(Glue { vm, shim });
    }
}

/// Keep equal to `PluginHostShim.EXIT_*`.
pub(crate) fn exit_reason_from_code(code: i32) -> ExitReason {
    match code {
        1 => ExitReason::Crashed,
        2 => ExitReason::KilledBySystem,
        3 => ExitReason::Stuck,
        4 => ExitReason::KilledByUs,
        _ => ExitReason::Unknown,
    }
}

/// `PluginHostShim.pid`: a process id, or -1 (none, or not running).
pub(crate) fn pid_from_jni(pid: i32) -> Option<u32> {
    u32::try_from(pid).ok().filter(|p| *p > 0)
}

/// `PluginHostShim.memory`: the host's resident bytes, or -1 (not known).
/// The host reports its own total only; there is no figure per plugin.
pub(crate) fn memory_from_jni(bytes: i64) -> Option<HostMemory> {
    u64::try_from(bytes).ok().map(|total_bytes| HostMemory {
        total_bytes,
        per_plugin: Vec::new(),
    })
}

fn kind_code(kind: HostKind) -> i32 {
    match kind {
        HostKind::Gpl => 0,
        HostKind::Other => 1,
    }
}

fn not_ready() -> String {
    "the Android plugin glue did not start".to_string()
}

/// Run `f` with an attached environment. A Java exception that `f` left
/// pending is cleared (and described) so the thread stays usable.
fn with_env<T>(
    f: impl FnOnce(&mut JNIEnv, &GlobalRef) -> jni::errors::Result<T>,
) -> Result<T, String> {
    let glue = GLUE.get().ok_or_else(not_ready)?;
    let mut env = glue
        .vm
        .attach_current_thread()
        .map_err(|e| format!("cannot attach to the Java VM: {e}"))?;
    match f(&mut env, &glue.shim) {
        Ok(v) => Ok(v),
        Err(e) => {
            let pending = env.exception_check().unwrap_or(false);
            if pending {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            Err(format!("JNI call failed: {e}"))
        }
    }
}

fn call_int(name: &str, sig: &str, args: &[JValue]) -> Result<i32, String> {
    with_env(|env, shim| env.call_static_method(shim, name, sig, args)?.i())
}

/// The launcher the engine uses on Android.
#[derive(Default)]
pub struct AndroidLauncher;

impl AndroidLauncher {
    pub fn new() -> Self {
        AndroidLauncher
    }
}

impl HostLauncher for AndroidLauncher {
    fn launch(&self, kind: HostKind) -> io::Result<HostConn> {
        let fd = call_int("launch", "(I)I", &[JValue::Int(kind_code(kind))])
            .map_err(io::Error::other)?;
        if fd < 0 {
            return Err(io::Error::other("the plugin host service did not start"));
        }
        // SAFETY: the shim detached this descriptor for us: it is open, ours,
        // and nothing else in this process uses it.
        let stream = UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
        let pid = call_int("pid", "(I)I", &[JValue::Int(kind_code(kind))])
            .ok()
            .and_then(pid_from_jni);
        Ok(HostConn { stream, pid })
    }

    fn kill(&self, kind: HostKind) {
        let _ = with_env(|env, shim| {
            env.call_static_method(shim, "kill", "(I)V", &[JValue::Int(kind_code(kind))])
                .map(|_| ())
        });
    }

    fn exit_reason(&self, kind: HostKind) -> ExitReason {
        call_int("exitReason", "(I)I", &[JValue::Int(kind_code(kind))])
            .map(exit_reason_from_code)
            .unwrap_or(ExitReason::Unknown)
    }

    fn memory(&self, kind: HostKind) -> Option<HostMemory> {
        let bytes = with_env(|env, shim| {
            env.call_static_method(shim, "memory", "(I)J", &[JValue::Int(kind_code(kind))])?
                .j()
        })
        .ok()?;
        memory_from_jni(bytes)
    }

    fn check_jit(&self) -> Result<(), String> {
        with_env(|env, shim| {
            let r = env.call_static_method(shim, "probeJit", "()Ljava/lang/String;", &[])?;
            let obj: JObject = r.l()?;
            if obj.is_null() {
                return Ok(None);
            }
            let why: String = env.get_string(&JString::from(obj))?.into();
            Ok(Some(why))
        })
        .and_then(|why| match why {
            None => Ok(()),
            Some(why) => Err(why),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_map_to_exit_reasons() {
        assert_eq!(exit_reason_from_code(0), ExitReason::Unknown);
        assert_eq!(exit_reason_from_code(1), ExitReason::Crashed);
        assert_eq!(exit_reason_from_code(2), ExitReason::KilledBySystem);
        assert_eq!(exit_reason_from_code(3), ExitReason::Stuck);
        assert_eq!(exit_reason_from_code(4), ExitReason::KilledByUs);
        // What the shim might one day add, or garbage: not a strike.
        assert_eq!(exit_reason_from_code(99), ExitReason::Unknown);
        assert_eq!(exit_reason_from_code(-1), ExitReason::Unknown);
    }

    #[test]
    fn pid_and_memory_from_the_shim() {
        assert_eq!(pid_from_jni(4242), Some(4242));
        assert_eq!(pid_from_jni(0), None);
        assert_eq!(pid_from_jni(-1), None);
        let m = memory_from_jni(300 * 1024 * 1024).unwrap();
        assert_eq!(m.total_bytes, 300 * 1024 * 1024);
        assert!(m.per_plugin.is_empty());
        assert_eq!(memory_from_jni(-1), None);
        assert_eq!(memory_from_jni(i64::MIN), None);
    }

    #[test]
    fn without_the_glue_nothing_starts_and_nothing_panics() {
        let l = AndroidLauncher::new();
        assert!(l.launch(HostKind::Gpl).is_err());
        l.kill(HostKind::Gpl);
        assert_eq!(l.exit_reason(HostKind::Other), ExitReason::Unknown);
        assert_eq!(l.memory(HostKind::Gpl), None);
        let why = l.check_jit().unwrap_err();
        assert!(why.contains("glue"), "{why}");
    }
}
