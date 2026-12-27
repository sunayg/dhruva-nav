// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The network filter of the host process (see [`deny_ip_sockets`]).

/// Deny the creation of IPv4 and IPv6 sockets for the rest of the life of
/// this process (and its threads), whatever a plugin or a bug in the host
/// might try: a seccomp filter that answers `socket(AF_INET | AF_INET6, ..)`
/// with EACCES. `io_uring_setup()` is refused too (EPERM): a ring can make
/// network calls without ever calling `socket()`. Everything else is allowed, Unix sockets included (the
/// engine's socket is one). Wasm plugins already have no network in WASI;
/// this stands behind that (spec §6.3, ruling of 2026-12-22).
///
/// `all_threads`: install on every thread of the process (needed when
/// threads exist already); otherwise on the calling thread, which is right
/// before any thread is started.
///
/// Only for x86_64 and aarch64 (Linux and Android). On another CPU there is
/// no filter and this says so on stderr.
#[cfg(all(
    any(target_os = "linux", target_os = "android"),
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub fn deny_ip_sockets(all_threads: bool) -> Result<(), String> {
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
        // A process that already has threads (an Android service) needs the
        // filter on all of them: seccomp(2) with TSYNC. Where that is not
        // possible (an old kernel, a thread with another filter) the calling
        // thread and the threads it starts later get it.
        if all_threads {
            const SET_MODE_FILTER: libc::c_long = 1;
            const FLAG_TSYNC: libc::c_long = 1;
            if libc::syscall(
                libc::SYS_seccomp,
                SET_MODE_FILTER,
                FLAG_TSYNC,
                &prog as *const libc::sock_fprog,
            ) == 0
            {
                return Ok(());
            }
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
pub fn deny_ip_sockets(_all_threads: bool) -> Result<(), String> {
    eprintln!("dhruva-plugin-host: no network filter for this system (WASI still has no network)");
    Ok(())
}
