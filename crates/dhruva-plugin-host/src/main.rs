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
//! - `--self-test-socket`: installs the network filter and prints what
//!   `socket()` gives for IPv4, IPv6 and Unix sockets (tests only).

use dhruva_plugin_host::{HostConfig, HostExit, probe_jit, run};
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
}

fn mode_from_args() -> Option<Mode> {
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next(), args.next()) {
        (Some("--fd"), Some(n), None) => n.parse().ok().filter(|n| *n >= 0).map(Mode::Serve),
        (Some("--probe-jit"), None, None) => Some(Mode::ProbeJit),
        (Some("--self-test-socket"), None, None) => Some(Mode::SelfTestSocket),
        _ => None,
    }
}

// ---------------------------------------------------------------- network filter

/// Deny the creation of IPv4 and IPv6 sockets for the rest of the life of
/// this process (and its threads), whatever a plugin or a bug in the host
/// might try: a seccomp filter that answers `socket(AF_INET | AF_INET6, ..)`
/// with EACCES. `io_uring_setup()` is refused too (EPERM): a ring can make
/// network calls without ever calling `socket()`. Everything else is allowed, Unix sockets included (the
/// engine's socket is one). Wasm plugins already have no network in WASI;
/// this stands behind that (spec §6.3, ruling of 2026-12-22).
///
/// Only for x86_64 and aarch64 (Linux and Android). On another CPU there is
/// no filter and this says so on stderr.
#[cfg(all(
    any(target_os = "linux", target_os = "android"),
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn deny_ip_sockets() -> Result<(), String> {
    #[cfg(target_arch = "x86_64")]
    const AUDIT_ARCH: u32 = 0xC000_003E; // EM_X86_64 | 64BIT | LE
    #[cfg(target_arch = "aarch64")]
    const AUDIT_ARCH: u32 = 0xC000_00B7; // EM_AARCH64 | 64BIT | LE

    // BPF opcodes and seccomp results (linux/bpf_common.h, linux/seccomp.h).
    const LD_W_ABS: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
    const JEQ_K: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
    const JGE_K: u16 = 0x35; // BPF_JMP | BPF_JGE | BPF_K
    const RET_K: u16 = 0x06; // BPF_RET | BPF_K
    const RET_ALLOW: u32 = 0x7fff_0000;
    const RET_KILL_PROCESS: u32 = 0x8000_0000;
    const RET_ERRNO: u32 = 0x0005_0000;
    // struct seccomp_data { int nr; __u32 arch; __u64 ip; __u64 args[6]; }
    const OFF_NR: u32 = 0;
    const OFF_ARCH: u32 = 4;
    const OFF_ARG0: u32 = 16;
    /// x32 system calls carry this bit; no host code uses them.
    const X32_BIT: u32 = 0x4000_0000;

    let ins = |code: u16, jt: u8, jf: u8, k: u32| libc::sock_filter { code, jt, jf, k };
    let filter = [
        /* 0 */ ins(LD_W_ABS, 0, 0, OFF_ARCH),
        /* 1 */ ins(JEQ_K, 1, 0, AUDIT_ARCH),
        /* 2 */ ins(RET_K, 0, 0, RET_KILL_PROCESS), // another ABI: not ours
        /* 3 */ ins(LD_W_ABS, 0, 0, OFF_NR),
        /* 4 */ ins(JGE_K, 0, 1, X32_BIT),
        /* 5 */ ins(RET_K, 0, 0, RET_KILL_PROCESS),
        /* 6 */ ins(JEQ_K, 6, 0, libc::SYS_io_uring_setup as u32), // -> deny EPERM
        /* 7 */ ins(JEQ_K, 0, 6, libc::SYS_socket as u32), // not socket(): allow
        /* 8 */ ins(LD_W_ABS, 0, 0, OFF_ARG0), // the domain
        /* 9 */ ins(JEQ_K, 2, 0, libc::AF_INET as u32), // -> deny EACCES
        /* 10 */ ins(JEQ_K, 1, 0, libc::AF_INET6 as u32), // -> deny EACCES
        /* 11 */ ins(RET_K, 0, 0, RET_ALLOW),
        /* 12 */ ins(RET_K, 0, 0, RET_ERRNO | libc::EACCES as u32),
        /* 13 */ ins(RET_K, 0, 0, RET_ERRNO | libc::EPERM as u32),
        /* 14 */ ins(RET_K, 0, 0, RET_ALLOW),
    ];
    let prog = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_ptr().cast_mut(),
    };
    // SAFETY: plain system calls; `prog` points at `filter`, which lives
    // until after the calls (the kernel copies the program).
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            return Err(format!(
                "PR_SET_NO_NEW_PRIVS: {}",
                std::io::Error::last_os_error()
            ));
        }
        if libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &prog as *const libc::sock_fprog,
        ) != 0
        {
            return Err(format!(
                "seccomp filter: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

#[cfg(not(all(
    any(target_os = "linux", target_os = "android"),
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
fn deny_ip_sockets() -> Result<(), String> {
    eprintln!("dhruva-plugin-host: no network filter for this system (WASI still has no network)");
    Ok(())
}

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
    if let Err(e) = deny_ip_sockets() {
        eprintln!("dhruva-plugin-host: {e}");
        return ExitCode::from(1);
    }
    println!("inet={}", socket_result(libc::AF_INET));
    println!("inet6={}", socket_result(libc::AF_INET6));
    println!("unix={}", socket_result(libc::AF_UNIX));
    println!("io_uring={}", io_uring_result());
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------- start

fn serve(fd: i32) -> ExitCode {
    // Before any thread exists, so every thread has the filter.
    if let Err(e) = deny_ip_sockets() {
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
