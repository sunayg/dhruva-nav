// SPDX-License-Identifier: GPL-3.0-or-later
//! `ProcessLauncher` against small shell scripts that stand in for the host
//! program, and `InProcessLauncher` against the real host.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dhruva_engine::HostKind;
use dhruva_engine::plugins::{ExitReason, HostLauncher, InProcessLauncher, ProcessLauncher};
use dhruva_plugin_protocol::{FromHost, PROTOCOL_VERSION, ToHost, read_frame, write_frame};

fn script(dir: &Path, body: &str) -> PathBuf {
    let p = dir.join("fake-host");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn launcher(body: &str) -> (tempfile::TempDir, ProcessLauncher) {
    let d = tempfile::tempdir().unwrap();
    let exe = script(d.path(), body);
    (
        d,
        ProcessLauncher::with_probe_timeout(exe, Duration::from_millis(600)),
    )
}

#[test]
fn probe_ok() {
    let (_d, l) = launcher("[ \"$1\" = --probe-jit ] && { echo ok; exit 0; }; exit 9");
    assert_eq!(l.check_jit(), Ok(()));
}

#[test]
fn probe_exit_3_means_plugins_off() {
    let (_d, l) = launcher("echo 'no executable memory'; exit 3");
    assert!(l.check_jit().is_err());
}

#[test]
fn probe_that_crashes_means_plugins_off() {
    let (_d, l) = launcher("kill -SEGV $$");
    assert!(l.check_jit().is_err());
}

#[test]
fn any_non_zero_exit_of_the_probe_means_plugins_off() {
    let (_d, l) = launcher("exit 1");
    assert!(l.check_jit().is_err());
}

#[test]
fn probe_that_hangs_times_out_and_is_ended() {
    let (_d, l) = launcher("exec sleep 30");
    let t0 = Instant::now();
    assert!(l.check_jit().is_err());
    assert!(t0.elapsed() < Duration::from_secs(8), "{:?}", t0.elapsed());
}

#[test]
fn probe_for_a_missing_program_means_plugins_off() {
    let l = ProcessLauncher::new(PathBuf::from("/nonexistent/dhruva-plugin-host"));
    assert!(l.check_jit().is_err());
    assert!(l.launch(HostKind::Gpl).is_err());
}

#[test]
fn the_child_gets_the_socket_as_fd_3() {
    // `cat` copies fd 3 back to fd 3 until it is closed.
    let (_d, l) = launcher("[ \"$1\" = --fd ] && [ \"$2\" = 3 ] && exec cat <&3 >&3; exit 9");
    let mut c = l.launch(HostKind::Gpl).unwrap();
    assert!(c.pid.is_some());
    c.stream.write_all(b"hello").unwrap();
    let mut buf = [0u8; 5];
    c.stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    c.stream.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"hello");
    // The child ends when the socket closes: exit 0 tells nothing.
    drop(c);
    assert_eq!(l.exit_reason(HostKind::Gpl), ExitReason::Unknown);
}

#[test]
fn exit_4_is_stuck() {
    let (_d, l) = launcher("exit 4");
    let _c = l.launch(HostKind::Gpl).unwrap();
    assert_eq!(l.exit_reason(HostKind::Gpl), ExitReason::Stuck);
}

#[test]
fn another_non_zero_exit_or_a_signal_is_a_crash() {
    let (_d, l) = launcher("exit 1");
    let _c = l.launch(HostKind::Gpl).unwrap();
    assert_eq!(l.exit_reason(HostKind::Gpl), ExitReason::Crashed);
    let (_d2, l2) = launcher("kill -SEGV $$");
    let _c = l2.launch(HostKind::Gpl).unwrap();
    assert_eq!(l2.exit_reason(HostKind::Gpl), ExitReason::Crashed);
}

#[test]
fn our_kill_is_ours_and_a_foreign_sigkill_is_the_system() {
    let (_d, l) = launcher("exec sleep 30");
    let _c = l.launch(HostKind::Gpl).unwrap();
    l.kill(HostKind::Gpl);
    assert_eq!(l.exit_reason(HostKind::Gpl), ExitReason::KilledByUs);
    let (_d2, l2) = launcher("kill -KILL $$");
    let _c = l2.launch(HostKind::Gpl).unwrap();
    assert_eq!(l2.exit_reason(HostKind::Gpl), ExitReason::KilledBySystem);
}

#[test]
fn memory_of_a_running_child_is_read() {
    let (_d, l) = launcher("exec sleep 30");
    let _c = l.launch(HostKind::Gpl).unwrap();
    let m = l.memory(HostKind::Gpl).expect("memory");
    assert!(m.total_bytes > 0);
    l.kill(HostKind::Gpl);
    let _ = l.exit_reason(HostKind::Gpl);
}

#[test]
fn total_ram_is_read_from_the_system() {
    let (_d, l) = launcher("exit 0");
    assert!(l.total_ram_bytes().unwrap() > (64 << 20));
}

#[test]
fn in_process_launcher_runs_the_real_host() {
    let l = InProcessLauncher::new();
    let mut c = l.launch(HostKind::Gpl).unwrap();
    write_frame(
        &mut c.stream,
        &ToHost::Hello {
            version: PROTOCOL_VERSION,
        },
    )
    .unwrap();
    let m: FromHost = read_frame(&mut c.stream).unwrap();
    assert_eq!(
        m,
        FromHost::Hello {
            version: PROTOCOL_VERSION
        }
    );
    // The engine closes: the host ends normally.
    drop(c);
    assert_eq!(l.exit_reason(HostKind::Gpl), ExitReason::Unknown);
}

#[test]
fn in_process_kill_ends_the_host() {
    let l = InProcessLauncher::new();
    let c = l.launch(HostKind::Gpl).unwrap();
    l.kill(HostKind::Gpl);
    assert_eq!(l.exit_reason(HostKind::Gpl), ExitReason::KilledByUs);
    drop(c);
}
