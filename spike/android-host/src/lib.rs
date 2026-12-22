// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Android spike (throwaway): the JNI entry of the plugin host.
//!
//! `PluginHostNative.runHost(fd, mode, workers, pulley)` is called by the
//! isolated service on its own thread, with one end of a socket pair. Modes:
//!
//! - 0: the real host, `dhruva_plugin_host::run`;
//! - 1: echo: every frame is written back as it came (transport timing);
//! - 2: flood: the host side misbehaves and sends 16 MB frames as fast as the
//!   engine takes them.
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
pub fn serve(fd: i32, mode: i32, workers: i32, pulley: bool) -> i32 {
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
            let cfg = HostConfig {
                workers: usize::try_from(workers).unwrap_or(2).max(2),
                epoch_tick: Duration::from_millis(10),
                pulley,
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
    pulley: i32,
) -> i32 {
    serve(fd, mode, workers, pulley != 0)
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
