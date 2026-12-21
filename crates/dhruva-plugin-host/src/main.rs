// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The `dhruva-plugin-host` program: started by the Dhruva engine, which
//! passes the socket as a file descriptor: `dhruva-plugin-host --fd 3`.
//!
//! Everything that affects the whole process (priority, exit code) is here;
//! the library's `run` touches nothing outside its own threads.

use dhruva_plugin_host::{HostConfig, run};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

/// Plugins run at low priority so they cannot starve the chart, the UI or
/// the engine tick (spec §6.3).
const NICE: libc::c_int = 10;

fn fd_from_args() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next(), args.next()) {
        (Some("--fd"), Some(n), None) => n.parse().ok().filter(|n| *n >= 0),
        _ => None,
    }
}

fn main() -> ExitCode {
    let Some(fd) = fd_from_args() else {
        eprintln!(
            "usage: dhruva-plugin-host --fd <n>  (started by the Dhruva engine, not by hand)"
        );
        return ExitCode::from(2);
    };
    // SAFETY: the engine passes an open socket as this descriptor and nothing
    // else in this process uses it.
    let conn = UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
    // Best effort: a failure only means normal priority.
    // SAFETY: plain system call with valid arguments.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, NICE);
    }
    match run(conn, HostConfig::default()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("dhruva-plugin-host: {e}");
            ExitCode::from(1)
        }
    }
}
