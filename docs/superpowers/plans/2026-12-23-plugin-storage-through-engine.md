<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Plugin storage through the engine: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The plugin host gets no file handles on any platform. A plugin's
data folder and the files a person picks for it are read and written by the
engine, in parts, on the host's request over the socket.

**Architecture:** A new `storage` WIT interface (by name, ≤ 1 MiB parts)
replaces the WASI preopen. `picked-file` stays a resource; its reads go to
the engine by pick id. The engine serves both on a bounded file pool, with
the quota, the link and name rules, and the low-disk rule. Every
per-frame handle passing (`FdIndex`, `Reply::File`, `Load.data_dir`,
`read_frame_with_fds`) is removed, and the host's own quota code with it.
Protocol version 4.

**Tech stack:** Rust (engine, host, protocol, SDK, test kit), Wasmtime 48,
WIT, Flutter integration test, GitHub Actions, Firebase Test Lab.

**Spec:** `docs/superpowers/specs/2026-12-21-plugin-system-design.md`,
decision 9, §6.2, §6.5, §6.6, §7.3, §10.3, §14.

## Global Constraints

- The host holds no file handle but its socket. A frame with handles
  attached is a broken frame: the reader closes them and fails the frame
  (`FrameError::UnexpectedFds`). The start-up socket handoff (`--fd` on
  Linux, `ParcelFileDescriptor` through Messenger on Android) stays.
- `PROTOCOL_VERSION` = 4.
- Part size: `MAX_FILE_PART_BYTES` = 1 MiB (1,048,576) of payload, for
  storage reads and writes and picked-file reads. A full part must decode
  under both sides' message budgets.
- Names (spec §10.3): 1–255 bytes; parts joined by `/`; ≤ 8 parts; each part
  matches `[A-Za-z0-9._-]+`, does not start with `.`, is not `.` or `..`,
  does not end in `.part`. Anything else: `HostError::BadInput`-style
  refusal with a plain message, never a trap.
- The engine opens every part from the plugin folder down with
  `openat(..., O_NOFOLLOW)` (folders with `O_DIRECTORY | O_NOFOLLOW`); it
  refuses anything that is not a plain file or folder. No `openat2` (starlte
  runs Linux 4.9).
- Quota: bytes plus 4 KiB per file; refuse before it goes over; quota 0 = no
  storage (every call refused). Downloads (`net` `to-file`) keep counting
  through the same cell. The low-disk rule stays: stop below 512 MiB free,
  resume above 768 MiB (`DISK_STOP_BELOW`, `DISK_RESUME_ABOVE`).
- Picked files: ≤ 4 open per plugin (`MAX_PICKED_OPEN` = 4); closed on drop,
  unload, stop, host death.
- File work runs on a bounded engine pool (like `FetchPool`), never on the
  supervisor thread or the engine tick. The host's wait for an answer obeys
  the call deadline, cancel and unload.
- Licences: host, protocol, api, sdk, testkit, `plugins/` are
  `Apache-2.0 OR MIT`; engine files GPL. SPDX header on every new file.
- Tests first, shown red. No wall-clock asserts in CI tests. Perf test is
  `#[ignore]`d, `--release`, prints MB/s, asserts no time.
- Builds: `dhruva-build`, `JOBS=2` (Wasmtime), scratch under
  `~/.cache/dhruva-scratch/plugins/`. No local Android or Gradle builds.
- Checks before each commit, for what changed: `cargo fmt --check`, clippy
  `-D warnings` (workspace; and `-p dhruva-engine --features test-hooks`;
  and `--manifest-path crates/dhruva-plugin-testkit/Cargo.toml`),
  `scripts/check-plugin-licences.sh`, `scripts/check-test-hooks-absent.sh`.

## Review Focus

1. A name with `..`, an absolute path, a backslash, a NUL, or a link planted
   in the folder (by the engine side, as a test fixture) never reaches
   outside the folder.
2. A host that dies mid-transfer leaves no engine file handle open and the
   quota equal to what is on disk.
3. A slow or stuck disk never delays the anchor alarm and never holds a
   host worker past the call deadline.
4. A write that would pass the quota writes nothing and says "no room".
5. A 100 MB file can be read in parts without the plugin's 128 MiB memory
   cap being hit.

---

### Task 1: Engine storage service (no protocol yet)

**Files:**
- Create: `crates/dhruva-engine/src/plugins/storage.rs` (GPL)
- Modify: `crates/dhruva-engine/src/plugins/mod.rs`, `files.rs` (share the
  name rule), `services.rs` (`QuotaCell` use)
- Test: `crates/dhruva-engine/tests/plugin_storage.rs`

**Interfaces (produces):**
- `pub fn check_name(name: &str) -> Result<(), &'static str>` (rules above).
- `pub struct Folder` opened on a plugin's folder with its `Arc<QuotaCell>`:
  `read(name, offset: u64, len: u32) -> Result<Vec<u8>, HostError>` (short
  at end of file, empty past it; `len` over `MAX_FILE_PART_BYTES` refused),
  `write(name, offset: u64, data: &[u8])` (creates the file and its folders;
  `offset` > size refused; quota checked first),
  `set_size(name, size: u64)`, `size(name) -> Option<u64>`,
  `list() -> Vec<(String, u64)>` (all files, ≤ 10,000, sorted by name),
  `remove(name)` (empty folders above it go too), `rename(from, to)`.
- `pub const MAX_FILE_PART_BYTES: usize = 1 << 20;` (in
  `dhruva-plugin-protocol`, re-exported) and `MAX_PICKED_OPEN: usize = 4`.
- A test hook (`test-hooks` feature) to make the next write fail as disk
  full (`ENOSPC`).

- [ ] Failing tests in `plugin_storage.rs`: round trip write/read in parts;
  read past end; write at offset > size refused; each bad name refused
  (`..`, `/a`, `a//b`, `a\b`, NUL, `.hidden`, `x.part`, 256 bytes, 9 parts);
  a symlink planted in the folder (to a file outside, and to a folder
  outside) is refused for read, write, list does not follow it; a FIFO in
  the folder is refused without blocking; quota: a write that would pass it
  writes nothing (file size unchanged), and `QuotaCell` used equals
  `scan_folder` after a run of writes, set-sizes, removes and renames;
  quota 0 refuses all; disk-full hook gives "no room" and leaves the
  quota count equal to disk.
- [ ] Implement `storage.rs` with `rustix` (`openat`, `O_NOFOLLOW`,
  `O_DIRECTORY`, `fstat`) walking from a folder fd.
- [ ] Commit `Plugins: the engine serves plugin storage by name`.

### Task 2: Protocol 4, WIT `storage`, host and engine wiring, handle passing removed

**Files:**
- Modify: `crates/dhruva-plugin-api/wit/host.wit`, `world.wit` (add
  `import storage;`, drop the WASI-files comment), `crates/dhruva-plugin-protocol/src/{msg.rs,frame.rs,lib.rs}`,
  `crates/dhruva-plugin-host/src/{linker.rs,runtime.rs,io.rs,caps.rs,store.rs,lib.rs}`,
  delete `crates/dhruva-plugin-host/src/quota.rs`,
  `crates/dhruva-engine/src/plugins/{supervisor.rs,outbox.rs,files.rs,services.rs}`
- Test: host and engine integration tests next to the existing ones
  (`crates/dhruva-plugin-host/tests/`, `crates/dhruva-engine/tests/plugin_*.rs`)

**Interfaces:**
- WIT, `@since(version = 0.1.0)`:
  ```wit
  interface storage {
      use types.{host-error};
      record stored-file { name: string, size-bytes: u64 }
      read: func(name: string, offset: u64, len: u32) -> result<list<u8>, host-error>;
      write: func(name: string, offset: u64, data: list<u8>) -> result<_, host-error>;
      set-size: func(name: string, size-bytes: u64) -> result<_, host-error>;
      size: func(name: string) -> result<option<u64>, host-error>;
      list: func() -> result<list<stored-file>, host-error>;
      remove: func(name: string) -> result<_, host-error>;
      rename: func(%from: string, to: string) -> result<_, host-error>;
  }
  ```
- Protocol: `Request::Storage(StorageOp)` with the seven ops above;
  `Request::PickedRead { pick: u64, offset: u64, len: u32 }`,
  `Request::PickedClose { pick: u64 }` (no answer). `Reply::Bytes(Vec<u8>)`
  (capped at `MAX_FILE_PART_BYTES`), `Reply::Size(Option<u64>)`,
  `Reply::Stored(Vec<StoredFile>)`, `Reply::Picked { pick: u64, name:
  String, size_bytes: u64 }` replaces `Reply::File`. Remove `FdIndex`,
  `Load.data_dir`, `read_frame_with_fds`/`write_frame_with_fds` (keep a
  reader that closes arrived handles and fails with `UnexpectedFds`).
  `PROTOCOL_VERSION` = 4.
- Host: no preopen; WASI filesystem still linked (the guest's std imports
  it) but with no folder, so `std::fs` fails cleanly; `quota.rs` and the
  `open-at` wrap go. `storage` and `picked-file.read` send requests and wait
  like the other engine calls (deadline, cancel, unload).
- Engine: storage and picked reads go to a bounded file pool (2 threads,
  queue bounded per plugin) and answer from there; the supervisor keeps the
  picked files map (≤ 4 per plugin) and drops a host's entries when it dies,
  unloads or stops a plugin; after a host death the quota is recounted from
  disk.

- [ ] Failing tests: a full 1 MiB `Reply::Bytes` and a full
  `StorageOp::Write` decode on both sides' budgets; a frame with handles is
  refused; engine refuses storage with quota 0 and without the plugin
  running; escape names refused end to end (real host, a test guest);
  over-quota write refused end to end; disk-full hook end to end; host
  killed mid-transfer (fake host sends a read then dies): engine's
  `/proc/self/fd` count back to where it was, picked map empty, quota equals
  disk; a slow storage answer (test hook delay) past the call deadline gives
  the plugin a deadline fault, not a stuck worker; the anchor alarm test
  under a storage flood stays on time; picked file: 5th open refused, drop
  frees a slot, reads in parts equal the file.
- [ ] Rewrite the test plugins that used WASI files (`plugins/` `fs-open`,
  `quota-fill`, any other) onto `storage`; add one that proves `std::fs`
  finds no folder.
- [ ] Implement; remove the dead code; protocol 4.
- [ ] Commit `Plugins: storage and picked files go through the engine; no file handles reach the host`.

### Task 3: SDK, test kit, docs, perf test, emulator test, Test Lab build

**Files:**
- Modify: `crates/dhruva-plugin-sdk/` (a `storage` module with
  `StorageFile` implementing `std::io::{Read, Write, Seek}` over parts),
  `crates/dhruva-plugin-testkit/` (fake storage on a temp folder with the
  same rules and quota; `.data_dir(path)` keeps working),
  `docs/plugins/*.md` (storage section; `std::fs` does not work),
  `app/integration_test/plugins_test.dart`, `.github/workflows/flutter.yml`
- Create: a perf test guest plugin under `plugins/` and
  `crates/dhruva-engine/tests/perf_storage.rs` (or next to the existing real
  host tests), a dispatch-only job `android-testlab-apks` in
  `.github/workflows/flutter.yml` (see the Test Lab item below for why it is
  in that file), and `scripts/plugins_testlab.sh` (GPL).

- [ ] SDK and test kit tests first: `StorageFile` round trip over several
  parts, seek, short reads; the test kit refuses the same bad names and
  quota.
- [ ] Perf test (`#[ignore]`, `--release`): the engine with the real host and
  a guest that reads a 20 MB and a 100 MB file (a forecast file is about
  5–20 MB; 100 MB is 20 MB × 5 as a safety factor), written on disk in a
  scratch folder in the plugin's data folder (manifest `storage_mib` ≥ 128),
  in 1 MiB parts, and returns a checksum; prints the total ms and MB/s for
  each size; checks the checksums.
- [ ] `plugins_test.dart`: also install a second test plugin
  (`storage-probe`, packed like range-rings) whose `init` writes a file in
  three parts, reads it back and sets a panel text "storage ok" (or the
  error); the test waits for that text.
  Fix the 10-minute teardown hang after a failure (find what never
  completes: the event subscription, the engine, or the temp folder).
- [ ] Android Test Lab build: the `android-testlab-apks` job in
  `.github/workflows/flutter.yml` (runs only on `workflow_dispatch`) builds
  `flutter build apk --debug --target-platform android-arm64
  --target=integration_test/plugins_test.dart` and
  `./gradlew app:assembleAndroidTest -Ptarget=integration_test/plugins_test.dart
  -Ptarget-platform=android-arm64`, uploads both as artifact
  `plugins-testlab`. `scripts/plugins_testlab.sh <artifact dir> MODEL:API...`
  runs them on Test Lab (model as in the spike script; API 29 or later) and
  prints the outcome. Why a debug build: the test hooks in
  `PluginTestChannel.kt` (`killForTest`) exist only in a debuggable build,
  and a profile build has none. Why a job in `flutter.yml` and not a
  workflow of its own: GitHub can dispatch a workflow only if the file is on
  the default branch, and a workflow file that exists only on this branch
  cannot be dispatched; `flutter.yml` is already there, so the job can be
  run on this branch (Actions > Flutter > Run workflow).
- [ ] Commit `Plugins: storage in the SDK, test kit and guide; perf and device tests`.
