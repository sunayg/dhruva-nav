// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The `dhruva-plugin-host` program: started by the Dhruva engine, which
//! passes the socket as a file descriptor: `dhruva-plugin-host --fd 3`.
//!
//! Everything that affects the whole process (priority, the network filter,
//! exit code) is here; the library's `run` touches nothing outside its own
//! threads.
//!
//! Other modes, for the engine's launcher and for tests:
//! - `--probe-jit`: can this device run generated machine code? Prints `ok`
//!   and exits 0, or prints one line why not and exits 3. Run it in a
//!   throwaway process: on some devices the system kills the process instead.
//! - `--self-test-socket-threads`: the same, with a thread that started
//!   before the filter (the Android case: the filter goes on every thread).
//! - `--self-test-socket`: installs the network filter and prints what
//!   `socket()` gives for IPv4, IPv6 and Unix sockets (tests only).

use dhruva_plugin_host::{HostConfig, HostExit, deny_ip_sockets, probe_jit, run};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

/// Plugins run at low priority so they cannot starve the chart, the UI or
/// the engine tick (spec §6.3).
const NICE: libc::c_int = 10;

enum Mode {
    Serve(i32),
    ProbeJit,
    SelfTestSocket,
    SelfTestSocketThreads,
}

fn mode_from_args() -> Option<Mode> {
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next(), args.next()) {
        (Some("--fd"), Some(n), None) => n.parse().ok().filter(|n| *n >= 0).map(Mode::Serve),
        (Some("--probe-jit"), None, None) => Some(Mode::ProbeJit),
        (Some("--self-test-socket"), None, None) => Some(Mode::SelfTestSocket),
        (Some("--self-test-socket-threads"), None, None) => Some(Mode::SelfTestSocketThreads),
        _ => None,
    }
}

// ---------------------------------------------------------------- self test

/// What `socket(domain, SOCK_STREAM)` gives: `ok` or the error name.
fn socket_result(domain: libc::c_int) -> &'static str {
    // SAFETY: plain system calls; the descriptor is closed at once.
    let fd = unsafe { libc::socket(domain, libc::SOCK_STREAM, 0) };
    if fd >= 0 {
        // SAFETY: `fd` is open and ours.
        unsafe { libc::close(fd) };
        return "ok";
    }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(libc::EACCES) => "EACCES",
        Some(libc::EPERM) => "EPERM",
        Some(libc::EAFNOSUPPORT) => "EAFNOSUPPORT",
        _ => "other error",
    }
}

/// What a raw `io_uring_setup(1, &params)` gives: `ok` or the error name.
/// (A ring would let a process make network calls without `socket()`.)
fn io_uring_result() -> &'static str {
    // struct io_uring_params is 120 bytes, all zero is a valid request.
    let mut params = [0u8; 120];
    // SAFETY: a plain system call with a valid, large enough buffer.
    let fd = unsafe { libc::syscall(libc::SYS_io_uring_setup, 1u32, params.as_mut_ptr()) };
    if fd >= 0 {
        // SAFETY: `fd` is open and ours.
        unsafe { libc::close(fd as libc::c_int) };
        return "ok";
    }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(libc::EPERM) => "EPERM",
        Some(libc::EACCES) => "EACCES",
        Some(libc::ENOSYS) => "ENOSYS",
        _ => "other error",
    }
}

fn self_test_socket() -> ExitCode {
    if let Err(e) = deny_ip_sockets(false) {
        eprintln!("dhruva-plugin-host: {e}");
        return ExitCode::from(1);
    }
    println!("inet={}", socket_result(libc::AF_INET));
    println!("inet6={}", socket_result(libc::AF_INET6));
    println!("unix={}", socket_result(libc::AF_UNIX));
    println!("io_uring={}", io_uring_result());
    ExitCode::SUCCESS
}

/// Like `self_test_socket`, but a thread that existed before the filter must
/// have it too (what the Android service needs: its threads exist already).
fn self_test_socket_threads() -> ExitCode {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let old = std::thread::spawn(move || {
        let _ = ready_tx.send(());
        let _ = go_rx.recv();
        (socket_result(libc::AF_INET), socket_result(libc::AF_INET6))
    });
    let _ = ready_rx.recv();
    if let Err(e) = deny_ip_sockets(true) {
        eprintln!("dhruva-plugin-host: {e}");
        return ExitCode::from(1);
    }
    let _ = go_tx.send(());
    let (inet, inet6) = old.join().unwrap_or(("panic", "panic"));
    println!("old_thread_inet={inet}");
    println!("old_thread_inet6={inet6}");
    println!("unix={}", socket_result(libc::AF_UNIX));
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------- start

fn serve(fd: i32) -> ExitCode {
    // Before any thread exists, so every thread has the filter.
    if let Err(e) = deny_ip_sockets(false) {
        eprintln!("dhruva-plugin-host: cannot install the network filter: {e}");
        return ExitCode::from(1);
    }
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
            // A stuck host asks to be restarted.
            ExitCode::from(if e == HostExit::Stuck { 4 } else { 1 })
        }
    }
}

fn main() -> ExitCode {
    match mode_from_args() {
        Some(Mode::Serve(fd)) => serve(fd),
        Some(Mode::SelfTestSocket) => self_test_socket(),
        Some(Mode::SelfTestSocketThreads) => self_test_socket_threads(),
        Some(Mode::ProbeJit) => match probe_jit() {
            Ok(()) => {
                println!("ok");
                ExitCode::SUCCESS
            }
            Err(e) => {
                println!("{}", e.lines().next().unwrap_or("failed"));
                ExitCode::from(3)
            }
        },
        None => {
            eprintln!(
                "usage: dhruva-plugin-host --fd <n>  (started by the Dhruva engine, not by hand)"
            );
            ExitCode::from(2)
        }
    }
}
