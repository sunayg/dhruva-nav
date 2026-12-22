// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Android spike (throwaway): the JNI entry of the plugin host.
//!
//! `PluginHostNative.runHost(fd, mode, workers)` is called by the
//! isolated service on its own thread, with one end of a socket pair. Modes:
//!
//! - 0: the real host, `dhruva_plugin_host::run`, after a seccomp filter that
//!   refuses socket(AF_INET) and socket(AF_INET6) (see [`install_seccomp`]);
//! - 1: echo: every frame is written back as it came (transport timing);
//! - 2: flood: the host side misbehaves and sends 16 MB frames as fast as the
//!   engine takes them.
//!
//! `PluginHostNative.jitProbe(force)` is for a separate throwaway isolated
//! process (`:jitprobe`): it compiles and runs a tiny module, so a process
//! that cannot make code executable (or is killed by SIGSYS for trying) never
//! is the real host.
//!
//! Nothing here is meant to be kept.

use dhruva_plugin_host::{HostConfig, run};
use dhruva_plugin_protocol::{FromHost, Offers, PluginId, write_frame};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// Payload of a flood frame: under the 16 MiB cap, 15.5 million bytes.
const FLOOD_BYTES: usize = 15_500_000;

fn echo(mut conn: UnixStream) -> i32 {
    loop {
        let mut head = [0u8; 4];
        if conn.read_exact(&mut head).is_err() {
            return 0;
        }
        let len = u32::from_le_bytes(head) as usize;
        let mut body = vec![0u8; len];
        if conn.read_exact(&mut body).is_err() {
            return 0;
        }
        if conn.write_all(&head).is_err() || conn.write_all(&body).is_err() {
            return 0;
        }
    }
}

fn flood(mut conn: UnixStream) -> i32 {
    let msg = FromHost::Loaded {
        plugin: PluginId("flood".to_string()),
        offers: Offers {
            layers: Vec::new(),
            panels: Vec::new(),
            commands: Vec::new(),
            settings_schema: None,
            wants: Vec::new(),
        },
        compiled: Some(vec![0x5A; FLOOD_BYTES]),
    };
    let mut frame = Vec::new();
    if write_frame(&mut frame, &msg).is_err() {
        return 3;
    }
    loop {
        if conn.write_all(&frame).is_err() {
            return 0;
        }
    }
}

/// Run one host session on `fd` (takes ownership). Returns 0 on a normal end.
pub fn serve(fd: i32, mode: i32, workers: i32) -> i32 {
    // SAFETY: the caller passes a descriptor it owns and uses no more.
    let conn = UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
    // Like the Linux host's main(): plugins at low priority. New threads
    // inherit it. Best effort.
    // SAFETY: plain system call.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
    match mode {
        0 => {
            // Before anything is served or any plugin loads.
            setenv("SPIKE_SECCOMP", &install_seccomp());
            let cfg = HostConfig {
                workers: usize::try_from(workers).unwrap_or(2).max(2),
                epoch_tick: Duration::from_millis(10),
            };
            match run(conn, cfg) {
                Ok(()) => 0,
                Err(_) => 1,
            }
        }
        1 => echo(conn),
        2 => flood(conn),
        _ => 2,
    }
}

/// `PluginHostNative.runHost`. Blocks until the session ends.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_dhruvanav_dhruva_plugins_PluginHostNative_runHost(
    _env: *mut c_void,
    _this: *mut c_void,
    fd: i32,
    mode: i32,
    workers: i32,
) -> i32 {
    serve(fd, mode, workers)
}

/// `PluginHostNative.abortSelf`: a deliberate `abort()` in the host (check 4).
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_dhruvanav_dhruva_plugins_PluginHostNative_abortSelf(
    _env: *mut c_void,
    _this: *mut c_void,
) {
    std::process::abort();
}

/// `PluginHostNative.dirAccess(dirfd, how)`: write a file in the folder the
/// app passed (check 8). `how` 0: `openat(dirfd, name)`; 1: through
/// `/proc/self/fd/<dirfd>/name`, which is what the host's WASI preopen does.
/// Returns 0, or the errno.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_dhruvanav_dhruva_plugins_PluginHostNative_dirAccess(
    _env: *mut c_void,
    _this: *mut c_void,
    dirfd: i32,
    how: i32,
) -> i32 {
    let errno = || std::io::Error::last_os_error().raw_os_error().unwrap_or(-1);
    if how == 0 {
        // SAFETY: valid C string and plain system calls on a descriptor the
        // caller gave us.
        unsafe {
            let fd = libc::openat(
                dirfd,
                c"spike-openat.txt".as_ptr(),
                libc::O_CREAT | libc::O_WRONLY | libc::O_TRUNC,
                0o600,
            );
            if fd < 0 {
                return errno();
            }
            let n = libc::write(fd, b"openat".as_ptr().cast(), 6);
            let e = if n == 6 { 0 } else { errno() };
            libc::close(fd);
            e
        }
    } else {
        let path = format!("/proc/self/fd/{dirfd}/spike-procfd.txt");
        match std::fs::write(path, b"procfd") {
            Ok(()) => 0,
            Err(e) => e.raw_os_error().unwrap_or(-1),
        }
    }
}

fn setenv(name: &str, value: &str) {
    if let (Ok(k), Ok(v)) = (std::ffi::CString::new(name), std::ffi::CString::new(value)) {
        // SAFETY: valid C strings; only the spike services read them.
        unsafe {
            libc::setenv(k.as_ptr(), v.as_ptr(), 1);
        }
    }
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(-1)
}

// ---------------------------------------------------------------- seccomp

#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: u32 = 0xC000_00B7;
#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: u32 = 0xC000_003E;
#[cfg(target_arch = "arm")]
const AUDIT_ARCH: u32 = 0x4000_0028;

#[repr(C)]
#[derive(Clone, Copy)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

const LD_W_ABS: u16 = 0x20;
const JEQ_K: u16 = 0x15;
const RET_K: u16 = 0x06;
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;

/// A narrow seccomp filter for the host: `socket(AF_INET, ..)` and
/// `socket(AF_INET6, ..)` fail with EACCES (SECCOMP_RET_ERRNO, not kill). Every
/// other call and every other socket family (AF_UNIX: the passed socket pair)
/// goes on as before. Installed on all threads (TSYNC) before the host serves
/// anything. Returns what happened, for the report.
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64", target_arch = "arm"))]
fn install_seccomp() -> String {
    let f = |code, jt, jf, k| SockFilter { code, jt, jf, k };
    let prog = [
        f(LD_W_ABS, 0, 0, 4),                                    // 0: arch
        f(JEQ_K, 0, 5, AUDIT_ARCH),                              // 1: other arch: allow
        f(LD_W_ABS, 0, 0, 0),                                    // 2: syscall number
        f(JEQ_K, 0, 3, libc::SYS_socket as u32),                 // 3: not socket: allow
        f(LD_W_ABS, 0, 0, 16),                                   // 4: args[0], the family
        f(JEQ_K, 2, 0, libc::AF_INET as u32),                    // 5: AF_INET: deny
        f(JEQ_K, 1, 0, libc::AF_INET6 as u32),                   // 6: AF_INET6: deny
        f(RET_K, 0, 0, SECCOMP_RET_ALLOW),                       // 7
        f(RET_K, 0, 0, SECCOMP_RET_ERRNO | libc::EACCES as u32), // 8
    ];
    let fprog = SockFprog {
        len: prog.len() as u16,
        filter: prog.as_ptr(),
    };
    // SAFETY: plain system calls; `fprog` and `prog` outlive them.
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            return format!("failed: no_new_privs errno {}", errno());
        }
        // SECCOMP_SET_MODE_FILTER = 1, SECCOMP_FILTER_FLAG_TSYNC = 1.
        if libc::syscall(libc::SYS_seccomp, 1, 1, &fprog as *const SockFprog) == 0 {
            return "installed (all threads)".to_string();
        }
        let tsync_errno = errno();
        // Old kernel, or threads with other filters: this thread and its children.
        if libc::prctl(libc::PR_SET_SECCOMP, 2, &fprog as *const SockFprog) == 0 {
            return format!("installed (calling thread only; TSYNC errno {tsync_errno})");
        }
        format!(
            "failed: seccomp errno {tsync_errno}, prctl errno {}",
            errno()
        )
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64", target_arch = "arm")))]
fn install_seccomp() -> String {
    "failed: architecture not supported by the spike".to_string()
}

// ---------------------------------------------------------------- JIT probe

/// `(module (func (export "f") (result i32) i32.const 42))`
const PROBE_WASM: &[u8] = &[
    0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, // header
    1, 5, 1, 0x60, 0, 1, 0x7f, // type
    3, 2, 1, 0, // function
    7, 5, 1, 1, b'f', 0, 0, // export
    10, 6, 1, 4, 0, 0x41, 42, 0x0b, // code
];

/// Compile a tiny module and run it.
pub fn probe_jit() -> Result<(), String> {
    let run = || -> wasmtime::Result<i32> {
        let mut cfg = wasmtime::Config::new();
        cfg.epoch_interruption(true);
        let engine = wasmtime::Engine::new(&cfg)?;
        let module = wasmtime::Module::new(&engine, PROBE_WASM)?;
        let mut store = wasmtime::Store::new(&engine, ());
        store.set_epoch_deadline(1_000_000);
        let inst = wasmtime::Instance::new(&mut store, &module, &[])?;
        inst.get_typed_func::<(), i32>(&mut store, "f")?
            .call(&mut store, ())
    };
    match run() {
        Ok(42) => Ok(()),
        Ok(v) => Err(format!("probe returned {v}")),
        Err(e) => Err(format!("{e:#}")),
    }
}

/// `PluginHostNative.jitProbe(force)`: runs in the throwaway `:jitprobe`
/// process. `force` != 0 is a debug switch that makes the probe fail. The
/// result goes into the environment variable `SPIKE_JIT_PROBE`, which the
/// probe service reads with `Os.getenv` and sends back. Returns 0 for ok.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_dhruvanav_dhruva_plugins_PluginHostNative_jitProbe(
    _env: *mut c_void,
    _this: *mut c_void,
    force: i32,
) -> i32 {
    let r = if force != 0 {
        Err("forced failure (debug flag)".to_string())
    } else {
        probe_jit()
    };
    let err: String = r
        .as_ref()
        .err()
        .map(|e| {
            e.chars()
                .filter(|c| c.is_ascii_graphic() || *c == ' ')
                .filter(|c| *c != '"' && *c != '\\')
                .take(300)
                .collect()
        })
        .unwrap_or_default();
    setenv(
        "SPIKE_JIT_PROBE",
        &format!(
            "{{\"cranelift_ok\":{},\"probe_error\":\"{err}\"}}",
            r.is_ok()
        ),
    );
    i32::from(r.is_err())
}
