// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The JNI entries of the Android host library (`libdhruva_plugin_host.so`).
//!
//! On Android the host runs inside an isolated service process (see
//! `PluginHostService.kt`), which loads this library and calls [`runHost`]
//! on a thread of its own with one end of a socket pair. The Linux program
//! (`main.rs`) does the same job with its own start-up code.
//!
//! The functions are plain `extern "system"` functions with raw pointers, so
//! this permissive crate needs no JNI crate. They are compiled on every
//! platform (so clippy and the tests see them) but nothing calls them
//! outside Android.
//!
//! [`runHost`]: Java_org_dhruvanav_dhruva_plugins_PluginHostService_runHost

use crate::{HostConfig, HostExit, deny_ip_sockets, probe_jit, run};
use std::ffi::c_void;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;

/// Plugins run at low priority (as in `main.rs`).
const NICE: libc::c_int = 10;

/// What `runHost` returns, and the exit status of the service process.
/// 4 is the same "stuck" code as the Linux program's.
pub const EXIT_OK: i32 = 0;
pub const EXIT_FAILED: i32 = 1;
pub const EXIT_STUCK: i32 = 4;
/// What `probeJit` returns when the device cannot run generated code.
pub const PROBE_FAILED: i32 = 3;

/// A line where it can be seen: logcat on Android (a service's stderr goes
/// nowhere), stderr elsewhere.
fn log_line(text: &str) {
    #[cfg(target_os = "android")]
    {
        #[link(name = "log")]
        unsafe extern "C" {
            fn __android_log_write(
                prio: libc::c_int,
                tag: *const libc::c_char,
                text: *const libc::c_char,
            ) -> libc::c_int;
        }
        const ANDROID_LOG_WARN: libc::c_int = 5;
        let line: String = text.chars().filter(|c| *c != '\0').collect();
        if let Ok(c) = std::ffi::CString::new(line) {
            // SAFETY: both strings are valid and NUL-terminated.
            unsafe {
                __android_log_write(ANDROID_LOG_WARN, c"dhruva-plugin-host".as_ptr(), c.as_ptr())
            };
        }
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("dhruva-plugin-host: {text}");
}

/// Serve the engine on `fd` (takes ownership) until it ends. The code is for
/// the service to exit with.
pub fn serve_fd(fd: i32) -> i32 {
    if fd < 0 {
        return EXIT_FAILED;
    }
    // SAFETY: the service passes a descriptor it owns and uses no more.
    let conn = UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
    // The process has threads already (binder, the runtime), so the filter
    // goes on all of them. If it cannot be installed the host still serves:
    // an isolated service has no network permission in any case, and the
    // filter only stands behind that.
    if let Err(e) = deny_ip_sockets(true) {
        log_line(&format!("no network filter: {e}"));
    }
    // Best effort: a failure only means normal priority.
    // SAFETY: plain system call with valid arguments.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, NICE);
    }
    match run(conn, HostConfig::android()) {
        Ok(()) => EXIT_OK,
        Err(HostExit::Stuck) => EXIT_STUCK,
        Err(e) => {
            log_line(&e.to_string());
            EXIT_FAILED
        }
    }
}

/// `PluginHostService.runHost(fd: Int): Int`. Blocks until the session ends.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_dhruvanav_dhruva_plugins_PluginHostService_runHost(
    _env: *mut c_void,
    _class: *mut c_void,
    fd: i32,
) -> i32 {
    // A panic must not unwind into the Java frames.
    std::panic::catch_unwind(|| serve_fd(fd)).unwrap_or(EXIT_FAILED)
}

/// `JitProbeService.probeJit(): Int`, in the throwaway `:jitprobe` process:
/// compiles and runs a tiny module. 0 for ok.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_dhruvanav_dhruva_plugins_JitProbeService_probeJit(
    _env: *mut c_void,
    _class: *mut c_void,
) -> i32 {
    match std::panic::catch_unwind(probe_jit) {
        Ok(Ok(())) => 0,
        _ => PROBE_FAILED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_descriptor_is_a_failure_not_a_crash() {
        assert_eq!(serve_fd(-1), EXIT_FAILED);
    }

    #[test]
    fn the_probe_entry_says_ok_here() {
        assert_eq!(
            Java_org_dhruvanav_dhruva_plugins_JitProbeService_probeJit(
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            0
        );
    }
}
