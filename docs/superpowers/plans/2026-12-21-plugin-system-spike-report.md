<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Plugin system: Android host spike report (Task 1)

Status: **done, 2026-12-23. Approach B (host in an isolated process) holds.**
Checks 1–7 pass on four physical phones (one API 29, three API 30) and on
the virtual MediumPhone.arm at API 29, 31, 33 and 36. Minimum Android is
API 29 (round 3 below). Results come from
`build/plugin_spike/<model>-api<N>/**/spike_check_<n>.json`.

Gate (plan Task 1, step 4, as changed in round 3): all of checks 1–7 PASS
on the minimum API and the newest → continue with approach B. Any FAIL →
stop; the fallback is approach C (host inside the app). Merge gate set
2026-12-22: one real physical API 29 phone must pass checks 1, 5 and 6, and
the physical API 30 runs lost to Test Lab's quota must be run again.

## Method

- Branch `claude/plugins-android-spike` (never merged). The real host crate
  (`dhruva-plugin-host`, Wasmtime 48, Cranelift) is built as
  `libspike_host.so` (`spike/android-host/`, JNI `runHost(fd, mode, workers)`), linked with `-Wl,-z,max-page-size=16384`, separate from
  `libdhruva_bridge.so`. One small change in the real host crate: a
  guard in the real host crate (a compiled component over 15 MiB is not sent back).
- `PluginHostService` is declared `isolatedProcess="true"`,
  `process=":pluginhost"`, `exported="false"`. `PluginHostShim` binds it with
  `BIND_AUTO_CREATE | BIND_WAIVE_PRIORITY`, makes a Unix socket pair with
  `Os.socketpair`, and passes one end as a `ParcelFileDescriptor` in a
  Messenger message (no AIDL). `SpikeApplication` does nothing when the
  process name ends in `:pluginhost` (cmdline fallback below API 28).
- The engine's side of the protocol is `libspike_client.so`
  (`spike/android-client/`, no Wasmtime): the real `dhruva-plugin-protocol`
  framing and bounded decoder, called from Dart through `dart:ffi` in
  `Isolate.run`. It stands in for the supervisor of Tasks 6–7.
- Guest: `plugins/bad/spike-probe` with commands `spin(ms)`, `grow(mib)`,
  `trap()`, `write-file(name)`, `route-loop(n)` and a job `spin`. Two more
  builds of it with generated code make a 5 MB and a 10 MB component
  (`scripts/build-spike-plugins.sh`).
- Tests: `app/integration_test/plugin_spike_test.dart`, run by the existing
  `MainActivityTest` (FlutterTestRunner). A spike MethodChannel
  (`SpikeChannel.kt`) lets Dart bind, kill and probe the service. Test names
  start with the check number; each writes `spike_check_<n>.json` to the
  app's external files dir. A check that cannot be measured fails with
  result NOT_MEASURABLE; it is never skipped.
- CI (`.github/workflows/android-spike.yml`, spike branch only) builds the
  profile arm64 APK, the instrumentation APK, the `.so` files, and checks the
  host library's LOAD alignment with `llvm-readelf`.
- Devices: Firebase Test Lab, project `dhruva-testlab-77210`. Rounds 1–3:
  virtual `MediumPhone.arm` (arm64 only) at API 26–36, and some physical
  phones (round 2). Merge-gate run: physical starlte (Galaxy S9) API 29,
  guamna (moto g play 2021), java (moto g20) and redfin (Pixel 5) API 30.
  Test Lab shuts down on **2027-09-30**.

## How to run

```bash
git push -u origin claude/plugins-android-spike      # runs "Android spike" in CI
gh run watch                                          # then:
gh run download <run-id> -n android-spike -D /tmp/android-spike
scripts/plugin_spike_testlab.sh /tmp/android-spike 26 36
```

## Which test covers which check

| Check | Test | PASS when |
|---|---|---|
| 1 | `check1_isolated_service_starts_and_jit_runs` | host uid is isolated, `.so` loads, `spin(10)` returns |
| 2 | `check2_epoch_stops_spin_within_100ms_of_deadline` | worst of 3 `spin(60000)` Deadline faults ≤ 100 ms after a 500 ms deadline |
| 3 | `check3_store_limits_stop_grow_600_at_512_mib` | `grow(600)` at 512 MiB gives OutOfMemory; host still answers |
| 4 | `check4_trap_recoverable_abort_kills_only_host_and_app_rebinds` | Trap fault, host lives; `abort()` gives binder death, new pid after re-bind, app lives |
| 5 | `check5_anchor_alarm_on_time_under_host_stress` | real engine anchor watch, simulator out of a 30 m circle: alarm within 2 s of the median of 3 host-free runs, under kill ×10, freeze, all workers spinning, 16 MB flood |
| 6 | `check6_isolated_process_has_no_files_network_or_location` | host cannot open app files or `databases/`, no AF_INET/AF_INET6 socket, no location; the same probe in the app succeeds (control) |
| 7 | `check7_16mb_message_round_trips_over_the_passed_socket` | 16,000,000-byte frame returns equal, protocol and raw |
| 8 | `check8_record_write_file_through_passed_directory` | record only |
| 9 | `check9_record_host_memory_visibility` | record only |
| 10 | `check10_record_exit_reasons` | record only |
| 11 | `check11_record_16kb_page_build` + CI `readelf` step | record; CI step fails if a LOAD segment is not 16 KB aligned |
| 12 | `check12_record_numbers` | record only |

Notes on how some checks are made:

- Check 5 time = alarm event minus first simulator fix event (both seen in
  Dart), so the engine's 1 s tick phase cancels. The engine runs in the app
  process; the host is never in its path (that is what is checked).
- Check 5, frozen: the app uid probably may not signal an isolated uid. The
  test tries `Os.kill(SIGSTOP)` first and records the errno; if refused, the
  host stops itself (`SIGSTOP` on its own pid) and the test confirms the stop
  by a `Ping` that gets no `Pong`. The report must say which method ran.
- Check 5, kill ×10: the service kills itself (`SIGKILL`) and the app
  re-binds, 10 times, paced to 900 ms each, while the alarm is timed.
  `abort()` is used once only (check 4).
- Check 5, flood: the host sends 15.5 MB `Loaded` frames without pause; the
  client decodes every one with the real bounded decoder.
- Check 8 tries a 0700 and a 0777 folder, and three routes: `openat(dirfd)`
  in the host (dir fd through binder), the `/proc/self/fd/N/..` path (what
  the host's WASI preopen uses), and the guest's own `write-file` with the
  dir fd sent over the socket in `Load`.

## Results

Merge-gate run, 2026-12-23: spike build b239454 (CI run 50989072309), all
physical phones. Check 5 Δ is the alarm time under stress minus the
host-free median (about 6 s); a Δ near 1000 ms is one engine tick (1 s),
inside the 2 s limit. "Frozen" used the self-`SIGSTOP` method on every
phone (the app uid may not signal an isolated uid).

### Must pass

| # | starlte 29 | guamna 30 | java 30 | redfin 30 | Numbers / notes |
|---|---|---|---|---|---|
| 1 | PASS | PASS | PASS | PASS | Cranelift runs; JIT probe ok; seccomp filter "installed (all threads)" |
| 2 | PASS | PASS | PASS | PASS | worst overshoot ms: 52 / 21 / 44 / 62 |
| 3 | PASS | PASS | PASS | PASS | `grow(600)` stopped at 512 MiB, host answers after |
| 4 | PASS | PASS | PASS | PASS | death seen ms: 931 / 2157 / 587 / 762; re-bind ms: 528 / 1177 / 519 / 475 |
| 5 | PASS | PASS | PASS | PASS | Δ ms kill10, frozen, spin, flood: starlte −1, 999, 997, 997; guamna 0, 0, 999, 1000; java 0, 1000, 0, 1000; redfin 0, 1001, 1000, 999 |
| 6 | PASS | PASS | PASS | PASS | no app files, `socket(AF_INET/6)` EACCES, `connect()` fails, no location |
| 7 | PASS | PASS | PASS | PASS | 16 MB protocol ms: 175 / 260 / 154 / 134; raw ms: 78 / 61 / 28 / 40 |

Earlier, round 3 on virtual MediumPhone.arm API 29, 31, 33, 36: checks 1–7
PASS on all. Check 14 (forced JIT probe failure): no host starts, the
notice "Plugins need a newer phone system" is recorded, the alarm with
plugins off is within 999 ms of the baseline.

### Record (starlte 29 unless named)

| # | Item | Result |
|---|---|---|
| 10 | exit reasons | API 29: none (needs API 30), only binder death. API 30: available; the host's unbind shows as `OTHER` "isolated not needed" |
| 11 | page size; 16 KB-linked `.so` | 4 KB pages on these phones; the 16 KB-linked host loads; LOAD alignment checked in CI |
| 12 | APK size | 77,979,218 bytes (profile, spike) |
| 12 | compile 5 MB / 10 MB component | 20.7 s / 50.9 s (starlte); 7.1–9.9 s / 14.2–20.8 s (API 30 phones). Too slow to do on the UI's watch: compile stays a background step with the cache |
| 12 | idle host RSS | 124 MB VmRSS (26 MB PSS) before loads; 566 MB VmRSS after the three test loads |
| 12 | echo 4 MB / 16 MB, protocol | 47 ms / 151 ms total |
| 12 | route-loop 1 M / 10 M (Cranelift) | 2.5 s / 15.7 s (starlte); 1.5–1.7 s for 1 M on API 30 |
| 8 | write through a passed folder | no route wrote a file (see Decisions) |
| 9 | host memory from the app | `/proc/<pid>/status` of the isolated host: denied (ENOENT); the host reports its own VmRSS and PSS |

## Round 1 findings (Test Lab, MediumPhone.arm)

- **API 26: Cranelift cannot run.** Every load fails with "unable to make
  memory executable ... Failed pipeline flush: Function not implemented
  (os error 38)": Wasmtime's code-publish step (membarrier SYNC_CORE) is not
  in that kernel. Pulley loaded and ran. Round 2: the host probes Cranelift
  at start-up and falls back to Pulley by itself (`engine`, `cranelift_ok`
  in every check JSON). Round 3 dropped Pulley (it was ~26x slower on route-loop).
- **API 36: all pass except 6**, because the isolated process could `socket()`
  AF_INET. That is not the property; round 2 requires `connect()` to fail
  (app listener on 127.0.0.1, and 8.8.8.8:53 / 1.1.1.1:443), with the app
  itself as the control.
- **10 MB guest: "no answer" was a host bug, not a hang.** The compiled
  component is about 2.7x the wasm (13 MB for 5 MB), so ~27 MB for 10 MB,
  over the 16 MiB frame cap. The host's writer drops a too-large frame
  silently (`FrameError::TooLarge` is ignored), so `Loaded` never arrives.
  Task 5 should send `compiled: None` (or split) when the bytes do not fit.
  The spike host now does that over 15 MiB. Round 2 times one compile
  (`check12b`) and records RSS before and after.

## Round 3 decisions (2026-12-22)

- **Minimum Android is 29.** No Pulley: the flag, feature and fallback are
  gone. The spike app's `minSdk` is 29. Reasons seen in round 2: API 26
  emulator kernels return ENOSYS for the `membarrier` call Wasmtime makes
  to publish code; on the physical SH-01L (API 28) the Android 9 app
  seccomp filter kills the process with SIGSYS for it.
- **JIT probe in a throwaway process.** The app binds a second isolated
  service (`JitProbeService`, process `:jitprobe`), which compiles and runs a
  tiny module and answers; then the app unbinds it. A death or silence is
  "not ok". Only after an ok probe does the app bind the real host. If the
  probe fails the host is not started and the app shows one notice, exactly:
  "Plugins need a newer phone system". The rest of the app runs normally.
  Every check JSON has `cranelift_ok` and `jit_probe`. A debug-only flag
  makes the probe fail; `check14_plugins_off_when_jit_probe_fails` shows
  that then no host starts, the notice is recorded and the anchor alarm
  stays within 2 s of a host-free run.
- **Seccomp network filter in the host (built).** The host's JNI entry
  installs, before `run` and before any plugin loads, a small BPF filter
  (`PR_SET_NO_NEW_PRIVS`, `seccomp(SET_MODE_FILTER, TSYNC)`, libc only):
  `socket(AF_INET)` and `socket(AF_INET6)` return EACCES
  (`SECCOMP_RET_ERRNO`, no kill); everything else, AF_UNIX included, is
  untouched. Check 6 requires connect() to fail on every target and
  records `seccomp_filter` / `seccomp_installed`; when installed it also
  requires socket(AF_INET/6) to fail.
- 10 MB compile finding (above): the host must not drop `Loaded` when the
  compiled bytes exceed the frame cap.

## Decisions

- Transport: a Unix socket pair, one end passed as a `ParcelFileDescriptor`
  in a Messenger message. Kept for the real host (Task 19).
- Shim: Messenger plus a JNI `runHost` in the host `.so`. Kept (Task 19).
- **Check 8 is not answered: plugin storage on Android is unproven.** No
  route wrote a file. The binder route failed in the test harness ("send
  failed (no service)") on every phone. With the folder sent over the
  socket, starlte (API 29) loaded the plugin but its write failed
  ("Permission denied (os error 2)", a relative path, so maybe the probe's
  own fault); on redfin (API 30) the load got no answer in 120 s. The real
  host opens the passed folder the same way (`/proc/self/fd/N` as a WASI
  preopen). Before merge, a plugin with `storage` must write and read back
  a file on an Android emulator and a physical API 29 phone.
- **Cause found, 2026-12-23 (CI run 51281447530, emulators API 29 and 36):
  SELinux stops the folder handle itself.** The real host died at every
  load with "the engine sent a message the host cannot use", right after
  `avc: denied { read } ... scontext=u:r:isolated_app ...
  tcontext=u:object_r:app_data_file ... tclass=dir`. An `isolated_app`
  process may not receive a handle to any of the app's own files: the
  kernel drops it at `recvmsg` and sets `MSG_CTRUNC`, which the host reads
  as a broken frame. So no handle to a file or folder in app storage can
  reach the host on Android: the plugin data folder, and any file the
  engine opens there for a plugin. The design needs another way for
  Android (for example, the engine does the file work and the host asks
  for it over the socket). Until then the fail-safe holds: the engine
  turns plugins off ("the plugin host kept stopping") and the rest of the
  app runs.
- Check 9 (memory): the app cannot read the isolated host's
  `/proc/<pid>/status`, so on Android the host reports its own memory and
  the engine treats a silent report as a fault (spec §6.6). Check 10: exit
  reasons exist only from API 30; on API 29 the engine relies on binder
  death.
- Gate: **continue with B.** Minimum Android is API 29.

## Caveats

- Test Lab virtual devices are not a boat phone. LMK, thermal limits and
  vendor task killers are not exercised. Check 10 cannot provoke
  `REASON_LOW_MEMORY`.
- MediumPhone.arm may use 4 KB pages; the 16 KB check is the CI alignment
  test plus "it loads".
- Numbers are from virtual arm64 devices on shared
  hosts: use them for ratios.
