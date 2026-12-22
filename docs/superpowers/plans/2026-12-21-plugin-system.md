<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Plugin system (stage 4) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** WebAssembly plugins that run in a separate plugin-host process,
draw vector layers, show panels and settings pages, raise notices, use the
network and user-picked files through the engine, and propose routes, marks
and tracks as drafts a person approves, without any way to harm the chart,
the alarms or route following.

**Architecture:** The engine (GPL) never runs plugin code. It starts a
plugin-host program (Apache-2.0 OR MIT, Wasmtime LTS + Cranelift) as a child
process on Linux and as an isolated Android service, and talks to it by
length-prefixed `postcard` messages it treats as untrusted. Everything a
plugin gives (layers, panels, notices, drafts) is stored and served by the
engine; Dart only shows it.

**Tech Stack:** Rust 2024, `wasmtime` 48 (LTS, `cranelift` +
`component-model`, never `winch`), `wit-bindgen` (guest), `postcard`,
`rusqlite`, `ed25519-dalek` (minisign format), `zip`, `sha2`, `hmac`,
`ureq` 3 (rustls) for the network broker, Flutter 3.50.3, Kotlin (Android
service shim), `flutter_rust_bridge` 2.13.0.

**Spec:** `docs/superpowers/specs/2026-12-21-plugin-system-design.md`
(approved 2026-12-21). Research: `2026-12-21-plugin-system-research-notes.md`.
Read §6, §7, §8, §9, §10, §12–§16 of the spec before any task.

## Global Constraints

- The engine process never links or loads Wasmtime. Only `dhruva-plugin-host` does. (spec §6.1) Two exceptions, both behind the cargo feature `in-process-host` of `dhruva-engine`: the test-only `InProcessLauncher` (dev-dependency use), and fallback C on Android if Task 1 fails. Release builds without fallback C never enable the feature.
- No alarm, chart, MOB or route-following path calls, waits on, or locks for anything plugin-related. Plugin work never takes the engine's `core` lock while the host is involved. (spec §3, §6.7)
- Licences: these paths are `Apache-2.0 OR MIT` and contain no GPL or OpenCPN code: `crates/dhruva-plugin-{api,sdk,protocol,host}` (and the Android host library built from the host crate), `plugins/` (sample and test plugins), `docs/plugins/` (the author guide), and `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/plugins/PluginHostService.kt` (it runs in the host process). The four crates depend on no GPL, LGPL or AGPL crate. Everything else, including `PluginHostShim.kt` (app process), stays GPL-3.0-or-later. (decision 7, §11.6)
- Plugins install as `.wasm` components only, compiled on the device; never accept `.cwasm`. (§6.3)
- Bounds, copied from spec §6.6: store memory 128 MiB default, ≤ 1 GiB Linux, ≤ 512 MiB Android; host process ≤ sum of caps + 256 MiB and ≤ ½ RAM (Linux) / ¼ RAM (Android); engine-side plugin data 128 MiB Linux / 64 MiB Android; data folder 64 MiB default, ≤ 1 GiB; layer 32 MiB, 200,000 features, 10,000 points per feature, replaced ≤ 1/s; plugin draw-list cache 16 MiB (8 MiB Android); panel 2,000 nodes, 256 KiB, depth 16, ≤ 10 updates/s to the app; settings schema 64 KiB, 200 fields; event queue 64 per plugin; drafts 20 per source, 24 h; notices 1/min/plugin; network 4 at once, 30 s connect; host→engine calls 100/s per plugin.
- Deadlines: `init` 10 s first run after install/update, else 5 s; quick calls 2 s from start of execution; jobs none (cancel flag, epoch trap 5 s after cancel). Epoch tick 10 ms. Heartbeat every 2 s, dead after 10 s in foreground. Strikes: 3 in 10 min turns a plugin off; 5 unclear host deaths in 10 min turn all off; back-off 1 s, 5 s, 30 s, then 5 min; a quiet hour resets. (§6.3, §6.4)
- Frame cap 16 MiB, checked before allocating. (§6.7)
- Opacity cap for plugin area fills: 50% (Day, Dusk), 35% (Night). (§9.2)
- Every new screen and widget works in Compact and Comfortable, reads sizes from `DhruvaSizes`, colours from `DhruvaColors`; tap targets ≥ 40 px (≥ 48 px Comfortable); Night has no white. New sizes go into `DhruvaSizes` with both values.
- UI text is plain short English. Units in names (`_nm`, `_kn`, `_deg`, `_m`).
- Rust: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`. Flutter in `app/`: `flutter analyze`, `dart format`, `flutter test -j 1`. Never edit generated bridge files by hand (`flutter_rust_bridge_codegen generate` in `app/`).
- No local Android builds beyond what a task says; heavy commands run as `flock /tmp/dhruva-build.lock nice -n 10 …` with `CARGO_BUILD_JOBS=4`. Android checks run in CI.
- Every new source file starts with its SPDX header: `GPL-3.0-or-later`, or `Apache-2.0 OR MIT` in the permissive paths listed above.
- Stage scope (spec §12): build only what §12 lists for stage 4. Fields, chart time, the time bar, chart queries, time-based layers, and the activate-route / arm-anchor draft kinds are reserved as `@unstable` WIT only.

## Merge order with other open branches

Tasks marked **⚠ shared files** edit files that these open branches also
change. The list comes from intersecting each task's files with
`git diff --name-only main...<branch>` plus the files each branch's plan
names (2026-12-21):

- **nav** = `claude/navigation-basics-9b945c` (stage 3, built);
- **sheet** = `claude/auto-chart-groups-63ca0a` ("what shows on the chart", part built; its app part, including the new `app/lib/map/chart_sheet.dart`, is still to come);
- **cm93** = `claude/cm93-design-b9b5f5` (plan only; it will add a crate, so it also touches `Cargo.lock`).

| Task | Shared files (branches) |
|---|---|
| 1 | none on this branch (the spike lives on its own branch) |
| 2 | `CLAUDE.md` (nav, sheet, cm93), root `Cargo.toml` (nav, cm93), `Cargo.lock` (nav, cm93) |
| 3 | none |
| 4 | root `Cargo.toml` (nav, cm93) |
| 5 | `Cargo.lock` (nav, cm93) |
| 6 | `crates/dhruva-engine/src/lib.rs` (nav), `crates/dhruva-engine/Cargo.toml` (cm93), `Cargo.lock` |
| 7 | `crates/dhruva-engine/src/engine.rs` (nav, sheet, cm93), `crates/dhruva-engine/Cargo.toml` (cm93) |
| 8 | `crates/dhruva-engine/Cargo.toml` (cm93), `Cargo.lock` |
| 9 | `crates/dhruva-engine/Cargo.toml` (cm93), `Cargo.lock` |
| 10, 11 | none (new files under `crates/dhruva-engine/src/plugins/`) |
| 12 | `crates/dhruva-engine/src/lib.rs` (nav) |
| 13 | `crates/dhruva-engine/Cargo.toml` (cm93), `Cargo.lock` |
| 14 | none (`crates/dhruva-s52/src/paint.rs` and `lib.rs` are not changed by those branches) |
| 15 | `app/rust/src/api.rs` + generated `app/lib/src/rust/*` (nav, sheet, cm93), `app/lib/engine/engine_api.dart` (nav, sheet, cm93), `app/test/fakes/fake_engine_api.dart` (nav, sheet, cm93), `app/test/engine_api_test.dart` (nav, sheet), `app/rust/Cargo.toml` (nav) |
| 16 | `app/lib/settings/settings_screen.dart` (nav), `app/lib/theme.dart` (nav, sheet) |
| 17 | `app/lib/map/chart_screen.dart` (nav, sheet, cm93), `app/lib/map/chart_sheet.dart` (sheet; created there) |
| 18 | `app/lib/map/chart_screen.dart` (nav, sheet, cm93), `app/lib/map/overlays.dart` (nav) |
| 19 | `app/android/app/src/main/AndroidManifest.xml` (nav), `app/rust/src/api.rs` + generated (nav, sheet, cm93). Not shared: `build.gradle.kts`, `app/linux/CMakeLists.txt`, `.github/workflows/*` |
| 20 | none |

Order: Tasks 1–5 only touch new crates plus root `Cargo.toml`, `Cargo.lock`
and `CLAUDE.md` (small, line-level conflicts; regenerate `Cargo.lock`
rather than merge it) and can be built now. Merge **nav** and the built
part of **sheet** into `main` and rebase before Task 6, because Tasks 6–9
and 12–13 change the engine crate. Task 17 needs **sheet**'s app part
merged (it adds rows to `chart_sheet.dart`). **cm93** touches the same
engine and bridge files; whichever of cm93 and this branch merges second
rebases.

## Review Focus

1. **A host that sends a valid-looking but huge or hostile message** (a 15 MiB panel tree that is 10,000 levels deep, a layer with NaN points, a plugin id it does not own) — the engine rejects it without stack overflow, big allocation or delay to anchor events. Test added to Task 7 (`hostile_host_never_delays_anchor`).
2. **The user turns a plugin off while it is running a job or holding a pending draft** — the job is cancelled, the draft disappears from the strip, its layers go, and nothing later arrives from it. Test added to Task 12 (`turning_off_drops_drafts_layers_and_late_messages`).
3. **Install of the same plugin id while an older version is running** (update) — the old instance is unloaded first, settings are kept, permissions are asked again only for what is new. Test added to Task 10 (`update_keeps_settings_and_asks_only_new`).
4. **The device has no network, or the master "Plugins may use the internet" switch is off, mid-download** — the request ends with a clear error, the partial file is removed, the folder quota is right. Test added to Task 13 (`switch_off_mid_download_cleans_up`).
5. **The app goes to the background on Android with an armed anchor watch and a busy plugin** — the host may be frozen or killed; no strike, no false "host hung" restart loop, anchor watch unaffected. Test added to Task 7 (`background_pause_is_not_a_fault`) and checked on device in Task 1 and Task 19.

---

## File structure

New crates (all `license = "Apache-2.0 OR MIT"` unless noted):

| Path | Responsibility |
|---|---|
| `crates/dhruva-plugin-api/wit/` | The WIT package `dhruva:plugin@0.1.0`: world `plugin`, stage 4 interfaces, stage 5/6 ones `@unstable` |
| `crates/dhruva-plugin-sdk/` | Rust guest SDK: `wit-bindgen` bindings plus helpers; used by plugins (built for `wasm32-wasip2`) |
| `crates/dhruva-plugin-protocol/` | Engine ↔ host messages, framing, bounded decoding, `PROTOCOL_VERSION` |
| `crates/dhruva-plugin-host/` | The host: Wasmtime embedding, per-plugin stores, call kinds, worker pool, heartbeat. A `bin` (`dhruva-plugin-host`, Linux) and a `cdylib` (`libdhruva_plugin_host.so`, Android, JNI entry) |
| `plugins/` (own Cargo workspace, excluded from the root one) | `range-rings` sample plugin and `bad/*` test plugins; built by `scripts/build-plugins.sh` into `target/plugins/*.wasm` |
| `crates/dhruva-engine/src/plugins/` (GPL) | `mod.rs` (PluginManager), `supervisor.rs`, `launcher.rs`, `validate.rs`, `store.rs` (plugins.sqlite), `package.rs`, `perms.rs`, `services.rs`, `panels.rs`, `notices.rs`, `layers.rs`, `net.rs`, `files.rs`, `engine_api.rs` (an `impl Engine` block with the public plugin methods) |
| `crates/dhruva-engine/src/drafts.rs` (GPL) | The drafts queue, shared with stage 6 |
| `app/lib/plugins/` (GPL) | Settings → Plugins, install screen, settings page from schema, panel renderer, plugin layer, drafts strip, notice banner |
| `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/plugins/` | `PluginHostService` (isolated), `PluginHostShim` |

---

### Task 1: Android plugin-host spike (blocking)

A throwaway spike on branch `claude/plugins-android-spike` cut from this
branch. Its only lasting output is a report. **If any must-pass check
fails, stop the plan and report to the coordinator for the user**; the
decided fallback is approach C on Android (spec decision 1), which changes
Tasks 7 and 19.

**Files:**
- Create (spike branch only): `spike/android-host/` — a minimal Rust cdylib with a JNI `start(fd)` that runs a Wasmtime 48 Cranelift engine (and, behind a flag, Pulley); a 20-line test component (`spike/android-host/guest/`, `wasm32-wasip2`) exporting `spin(ms: u32)`, `grow(mib: u32)`, `trap()`, `write-file(name)`, `route-loop(n: u32)` (a float-heavy loop standing in for routing); an isolated `Service` and a hidden debug screen added to the real Dhruva app on the spike branch, so the real anchor watch runs beside it.
- Create (this branch, kept): `docs/superpowers/plans/2026-12-21-plugin-system-spike-report.md`.

- [ ] **Step 1: Build the spike** — the service is declared `android:isolatedProcess="true" android:process=":pluginhost" android:exported="false"`; the app binds with `BIND_AUTO_CREATE or BIND_WAIVE_PRIORITY`; a socket pair end (or `ParcelFileDescriptor`) and a directory fd are passed through the binder interface. The host library is a separate `.so`, not the app's bridge library. The `Application` class used by the spike app is a stub that does nothing when `Application.getProcessName()` ends in `:pluginhost`.
- [ ] **Step 2: Run on CI emulator** (API 29 x86_64 and newest x86_64; minimum raised from 26 to 29 on 2026-12-22, see the plugin design §13) via an androidTest, and **ask the user to run the APK on one real arm64 phone** (send the APK with SendUserFile; local Android builds stay off the desktop). Record each check below as PASS / FAIL with numbers.

Must pass:
1. The isolated service starts, loads its `.so`, and Cranelift JIT runs the component (`spin(10)` returns).
2. Epoch interruption stops `spin(60000)` within 100 ms of a deadline.
3. `StoreLimits` stops `grow(600)` with a trap at a 512 MiB cap, and the process lives.
4. `trap()` is a recoverable trap; a deliberate `abort()` in the host kills only the `:pluginhost` process; the app sees the binder death and re-binds.
5. With the anchor watch armed on the simulator and the simulated boat sent out of the circle, the anchor alarm sounds on time (within 2 s of a host-free run) while the host is: killed 10 times in a row; frozen (`kill -STOP` via adb on the emulator); running `spin` on every worker; flooding the socket with 16 MB messages.
6. The isolated process cannot open the app's files (`/data/data/<pkg>/databases`), cannot open a network socket, and has no location.
7. A 16 MB message over the passed socket round-trips; time recorded.

Check and record (decide the fallback in the report):
8. `write-file` through the passed directory fd: works, or is refused by SELinux (then Task 9 serves storage over the socket).
9. Can the app read the host's memory freshly (`/proc/<pid>/status` VmRSS, `Debug.getMemoryInfo` via the host itself, `ActivityManager.getProcessMemoryInfo` age)? Record which works; fallback is the host capping its own allocator.
10. Exit reason: `ActivityManager.getHistoricalProcessExitReasons` on API ≥ 30 distinguishes LMK from crash; on API 29 record what is available.
11. 16 KB page build: the `.so` linked with `-z max-page-size=16384` loads.
12. Numbers: APK size growth (host `.so` per ABI), compile time of a 5 MB and 10 MB component on the phone, idle host RSS, round-trip time of a 4 MB and a 16 MB message both ways, `route-loop` time under Cranelift and Pulley (spec §13 items 2 and 3).

- [ ] **Step 3: Write the report** with the table of results, the chosen transport (socket pair vs `ParcelFileDescriptor`), the shim shape (JNI from Rust via `JNI_OnLoad`, or a method channel), and the answers to 8–10. Commit only the report on this branch:

```bash
git add docs/superpowers/plans/2026-12-21-plugin-system-spike-report.md
git commit -m "Plugins: Android host spike report" -- docs/superpowers/plans/2026-12-21-plugin-system-spike-report.md
```

- [ ] **Step 4: Gate.** All of 1–7 PASS → continue. Any FAIL → stop, send the coordinator the report, wait.

---

### Task 2: Crates, licences and the CLAUDE.md rule ⚠ shared files (`CLAUDE.md`, root `Cargo.toml`, `Cargo.lock`)

**Files:**
- Create: `crates/dhruva-plugin-{api,sdk,protocol,host}/Cargo.toml` and `src/lib.rs` (empty modules), each crate's `LICENSE-APACHE` and `LICENSE-MIT` (standard texts), `crates/dhruva-plugin-host/src/main.rs` (prints usage, exits 2)
- Create: `scripts/check-plugin-licences.sh` — runs `cargo metadata --format-version 1` and fails if any crate in the dependency tree of `dhruva-plugin-host` or `dhruva-plugin-protocol` has a licence expression that cannot be satisfied without a GPL, LGPL or AGPL licence (MPL-2.0 and permissive licences pass), or is any `dhruva-*` crate other than the four permissive ones
- Create: `CONTRIBUTING.md` (or modify if present) — one paragraph: contributions to the four crates are accepted under "Apache-2.0 OR MIT"
- Modify: root `Cargo.toml` (members), `.github/workflows/rust.yml` (run the script), `CLAUDE.md`

- [ ] **Step 1: Write the failing check.** Add the script and a CI step `- run: scripts/check-plugin-licences.sh`. Run it locally before the crates exist: expect "crate dhruva-plugin-host not found" and exit 1.
- [ ] **Step 2: Add the crates.** Each `Cargo.toml` sets `license = "Apache-2.0 OR MIT"` (not `license.workspace`). `dhruva-plugin-sdk` is **not** a root workspace member (it builds for `wasm32-wasip2`; it is a path dependency of `plugins/`). Host depends on `wasmtime = { version = "48", default-features = false, features = ["cranelift", "component-model", "runtime", "std", "parallel-compilation"] }` (no `cache`: the engine keeps compiled bytes, the host has no files of its own) and `dhruva-plugin-protocol`. Run the licence script against exactly this feature set and record its output in the commit body.
- [ ] **Step 3: Edit CLAUDE.md.** Under "Code and tests", replace the licence line with:

```markdown
- Licence GPL-3.0-or-later. Every source file starts with an SPDX header
  (`SPDX-License-Identifier: GPL-3.0-or-later`). Exception, decided
  2026-12-21 (plugin design §11): these are `Apache-2.0 OR MIT` and hold
  no GPL or OpenCPN code: `crates/dhruva-plugin-api`,
  `crates/dhruva-plugin-sdk`, `crates/dhruva-plugin-protocol`,
  `crates/dhruva-plugin-host` (and the Android host library built from
  it), `plugins/`, `docs/plugins/`, and
  `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/plugins/PluginHostService.kt`.
  The four crates depend on no GPL, LGPL or AGPL crate
  (`scripts/check-plugin-licences.sh`). OpenCPN code (GPLv2+) may be
  ported elsewhere; keep its notice and any Apache-2.0 notices.
```

Also add `crates/dhruva-plugin-*` and `plugins/` to the "Layout and architecture" list, one line each.
- [ ] **Step 4: Verify.** `scripts/check-plugin-licences.sh` exits 0; `cargo fmt --check && cargo clippy --workspace -- -D warnings && cargo test --workspace` pass.
- [ ] **Step 5: Commit** `Plugins: permissive plugin crates and the licence rule` (body: why, from decision 7).

---

### Task 3: Protocol messages and bounded framing

**Files:**
- Create: `crates/dhruva-plugin-protocol/src/{lib.rs,msg.rs,frame.rs}`, `tests/frame.rs`

**Interfaces — Produces:**
- `pub const PROTOCOL_VERSION: u16 = 1; pub const MAX_FRAME_BYTES: u32 = 16 * 1024 * 1024;`
- `pub struct PluginId(pub String)` (reverse-DNS, ≤ 128 bytes); `pub struct CallId(pub u64)`; `pub struct ReqId(pub u64)`
- `pub enum ToHost { Hello { version: u16 }, Load { plugin: PluginId, wasm: Vec<u8>, compiled: Option<Vec<u8>>, limits: Limits, first_run: bool, settings_json: String, permissions: Vec<Permission>, data_dir: Option<FdIndex> }, Unload { plugin: PluginId }, Call { id: CallId, plugin: PluginId, call: Call }, Reply { req: ReqId, result: Result<Reply, HostError> }, Cancel { plugin: PluginId, job: u64 }, Pause, Resume, Ping { n: u64 }, Shutdown }`
- `pub enum FromHost { Hello { version: u16 }, Loaded { plugin: PluginId, offers: Offers, compiled: Option<Vec<u8>> }, LoadFailed { plugin: PluginId, text: String }, CallDone { id: CallId, result: Result<CallOutput, String> }, Fault { plugin: PluginId, kind: FaultKind, text: String }, Request { plugin: PluginId, req: ReqId, request: Request }, Pong { n: u64 } }`
- `pub enum FaultKind { Trap, Deadline, OutOfMemory, StackOverflow }`
- `pub struct Limits { memory_bytes: u64, init_ms: u32, quick_ms: u32 }`
- `pub enum Call { Init, Event(Event), Ui { panel: String, node: String, action: UiAction }, Command { name: String, args: Vec<(String, Value)> }, Job { job: u64, name: String, args: Vec<(String, Value)> } }`
- `pub enum Request { Log(LogLine), SetLayer(LayerData), RemoveLayer(String), SetPanel { panel: String, tree: UiNode }, UpdateNode { panel: String, node: UiNode }, Notice(Notice), Propose(DraftProposal), ReadFix, ReadRoutes, ReadRoute(String), Fetch(FetchRequest), PickFile { title: String, extensions: Vec<String> }, Progress { job: u64, fraction: Option<f32>, text: String } }`
- Data types `Event`, `Value`, `UiNode`, `UiAction`, `LayerData`, `Feature`, `Notice`, `DraftProposal`, `FetchRequest`, `Reply`, `Offers`, `Permission`, `HostError` mirror the WIT of Task 4 one-to-one (same names in `snake_case`; `UiNode` is `{ id: String, kind: UiKind, children: Vec<UiNode> }`).
- `pub fn write_frame<W: Write, M: Serialize>(w: &mut W, m: &M) -> Result<(), FrameError>`; `pub fn read_frame<R: Read, M: DeserializeOwned>(r: &mut R) -> Result<M, FrameError>`; `pub enum FrameError { Io(io::Error), TooLarge(u32), Truncated, Decode(String), TooManyFds(usize), UnexpectedFds }`
- File handles: a message never carries a raw fd number. Fields that pass a handle are `FdIndex(pub u8)`, an index into the frame's ancillary list. `pub fn write_frame_with_fds<M: Serialize>(s: &UnixStream, m: &M, fds: &[BorrowedFd]) -> Result<(), FrameError>` sends the whole frame with `sendmsg` and `SCM_RIGHTS` (via `rustix`, Apache-2.0/MIT); `pub fn read_frame_with_fds<M: DeserializeOwned>(s: &UnixStream) -> Result<(M, Vec<OwnedFd>), FrameError>` uses `recvmsg` with `MSG_CMSG_CLOEXEC`. At most `MAX_FDS_PER_FRAME = 4`. Every received fd is an `OwnedFd`, so any the message does not use is closed when dropped. `Load.data_dir` and `Reply::File(FdIndex)` carry handles; Task 10 (data folder) and Task 13 (picked files) use these functions.
- `pub fn tree_depth(n: &UiNode) -> usize` — iterative (no recursion), stops counting past 17.

- [ ] **Step 1: Failing tests** in `tests/frame.rs`:
  - `round_trips_every_message_kind` — one of each `ToHost`/`FromHost` variant survives `write_frame`→`read_frame`.
  - `refuses_length_over_cap_before_allocating` — a 4-byte prefix of `MAX_FRAME_BYTES + 1` gives `TooLarge(16_777_217)` and reads no more bytes.
  - `truncated_frame_is_an_error` — prefix 100, 10 bytes follow, EOF → `Truncated`.
  - `garbage_is_decode_error` — 20 random bytes under a valid prefix → `Decode(_)`.
  - `passed_fd_is_readable_on_far_side` — write a temp file, send its fd with a `Load`, read the same bytes from the received `OwnedFd`.
  - `extra_fds_are_closed` — send 3 fds with a message that uses 1; the other 2 are closed after the receiver drops them (check with `fcntl(F_GETFD)` failing on their numbers).
  - `more_than_four_fds_refused` — `TooManyFds(5)`.
  - `deep_tree_depth_is_iterative` — a 100,000-level `UiNode` chain built in a loop gives `tree_depth == 17` without stack overflow (run on a thread with 64 KiB stack).
- [ ] **Step 2:** `cargo test -p dhruva-plugin-protocol` — FAIL (missing items).
- [ ] **Step 3: Implement.** Length prefix is `u32` little-endian; `read_frame` checks it against the cap, then `read_exact` into a `Vec` of that length, then `postcard::from_bytes`. `postcard` and `serde` only (both MIT/Apache).
- [ ] **Step 4:** tests PASS.
- [ ] **Step 5: Commit** `Plugins: engine–host protocol and framing`.

---

### Task 4: WIT package, guest SDK and test plugins

**Files:**
- Create: `crates/dhruva-plugin-api/wit/{world.wit,types.wit,host.wit,guest.wit,reserved.wit}`
- Create: `crates/dhruva-plugin-sdk/{Cargo.toml,src/lib.rs}` (`wit-bindgen` `generate!` over `../dhruva-plugin-api/wit`, plus `export_plugin!` re-export)
- Create: `plugins/Cargo.toml` (workspace, `[workspace] members = ["range-rings", "bad/*"]`), `plugins/range-rings/`, `plugins/bad/{spin-quick,spin-job,memory-hog,stack-overflow,trap-init,huge-layer,notice-flood,deep-panel}/`, `plugins/README.md`
- Create: `scripts/build-plugins.sh` — `cargo build --release --target wasm32-wasip2 --manifest-path plugins/Cargo.toml` then copies each `.wasm` to `target/plugins/<name>.wasm`
- Modify: `.github/workflows/rust.yml` (`targets: wasm32-wasip2`; run `scripts/build-plugins.sh` before `cargo test`), root `Cargo.toml` (`exclude = [..., "plugins"]`)

**Interfaces — Produces** (WIT, `package dhruva:plugin@0.1.0;`):
- `world plugin { import log; import settings; import nav; import routes; import layers; import ui; import notices; import drafts; import files; import net; import jobs; export guest; }` with WASI 0.2 filesystem for the data folder.
- `interface guest { init: func(ctx: init-context) -> result<offers, string>; on-event: func(e: event); on-ui: func(panel: string, node: string, action: ui-action); run-command: func(name: string, args: list<arg>) -> result<value, string>; run-job: func(job: u64, name: string, args: list<arg>) -> result<value, string>; }`
- `offers` = `{ layers: list<layer-info>, panels: list<panel-info>, commands: list<command-info>, settings-schema: option<string> /* JSON Schema subset */, wants: list<event-kind> }`; `command-info` has `effect: effect-class` (`reads | computes | network | proposes`), `is-job: bool`, `takes-position: bool`.
- Host interfaces as spec §7.3 table, stage 4 rows. Colour roles: `enum colour-role { primary, secondary, muted, good, caution, danger, ramp0 … ramp9 }`. Symbols: `enum plugin-symbol { arrow, barb, dot, cross, flag, boat }` plus `s52(u16)`.
- `reserved.wit`: `@unstable(feature = fields)` `interface fields`, `@unstable(feature = chart-query)` `interface chart-query`, `@unstable(feature = chart-time)` event cases in a separate `interface time-events`, draft kinds `activate-route`, `arm-anchor` in `@unstable(feature = stage6-drafts) interface drafts-later`. Signatures as spec §7.5.

- [ ] **Step 1: Failing build.** Write `plugins/range-rings` against the SDK: settings schema with `mark_name: string`, `ring_step_nm: number (unit nm, min 0.1, max 10, default 1)`, `rings: integer (1..10, default 3)`; offers one layer `rings` and one panel `main` with a `facts` node and a button `refresh`; reads saved marks (`routes`), publishes circles as polylines with role `primary` and labels "1 nm", "2 nm". Run `scripts/build-plugins.sh` — FAIL (no SDK).
- [ ] **Step 2: Write the WIT and SDK** until `scripts/build-plugins.sh` builds `range-rings.wasm` and all `bad/*`. Each bad plugin does exactly its name in the named place: `spin-quick` loops forever in `on-event`; `spin-job` loops in `run-job` ignoring cancel; `memory-hog` grows 1 MiB per call to 2 GiB in `init`; `stack-overflow` recurses in `run-command("go")`; `trap-init` calls `unreachable` in `init`; `huge-layer` publishes 300,000 features; `notice-flood` raises 1,000 notices in `init`; `deep-panel` sets a panel 10,000 levels deep.
- [ ] **Step 3: Verify** `wasm-tools component wit target/plugins/range-rings.wasm` prints `dhruva:plugin@0.1.0` (install `wasm-tools` in CI with `cargo install --locked wasm-tools`).
- [ ] **Step 4: Commit** `Plugins: WIT API 0.1, Rust SDK and test plugins`.

---

### Task 5: The plugin host (Linux process)

**Files:**
- Create: `crates/dhruva-plugin-host/src/{lib.rs,runtime.rs,store.rs,pool.rs,linker.rs,io.rs}`, `src/main.rs` (arg `--fd <n>`), `tests/host.rs`, `tests/common/mod.rs` (spawns `host::run(stream)` on a thread with a `UnixStream::pair()` and gives the test the other end)

**Interfaces:**
- Consumes: Task 3 types; Task 4 `target/plugins/*.wasm`.
- Produces: `pub fn run(conn: UnixStream, cfg: HostConfig) -> Result<(), HostExit>`; `pub struct HostConfig { workers: usize /* default max(2, cores - 1) */, epoch_tick: Duration /* 10 ms */ }`. One worker is always kept for quick calls, so jobs run on `workers - 1` (at least 1).. Binary: `dhruva-plugin-host --fd 3` sets nice 10 (`libc::setpriority`) then calls `run`.

- [ ] **Step 1: Failing tests** in `tests/host.rs` (each loads a plugin with `ToHost::Load`, `Limits { memory_bytes: 128 MiB, init_ms: 5000, quick_ms: 2000 }`):
  - `hello_reports_protocol_version` — `Hello { version: 1 }` back.
  - `range_rings_loads_and_offers` — `Loaded` lists layer `rings`, panel `main`, 3 settings fields; `compiled` is `Some`.
  - `compiled_bytes_reload_without_compiling` — second `Load` with `compiled` set loads in < 50 ms.
  - `quick_call_overrun_is_deadline_fault` — `spin-quick` event → `Fault { kind: Deadline }` within 2.5 s; another plugin's call still completes.
  - `job_ignoring_cancel_is_trapped_5s_after_cancel` — `spin-job` + `Cancel` → `Fault { kind: Deadline }` between 5.0 and 5.5 s after cancel.
  - `memory_cap_traps_the_plugin_only` — `memory-hog` → `Fault { kind: OutOfMemory }` or `LoadFailed`; host still answers `Ping`.
  - `stack_overflow_is_a_fault` — `Fault { kind: StackOverflow }`.
  - `trap_in_init_is_load_failed`.
  - `ping_answered_while_all_workers_busy` — with `workers = 2`, one `spin-job` running and one `spin-quick` call running, `Ping` gets `Pong` in < 100 ms.
  - `quick_worker_kept_free_from_jobs` — with `workers = 2` and 2 jobs queued (one runs, one waits), a quick call still runs within its 2 s.
  - `undecodable_frame_ends_host_cleanly` — garbage in → `run` returns `Err(HostExit::Protocol)`.
- [ ] **Step 2:** `cargo test -p dhruva-plugin-host` — FAIL.
- [ ] **Step 3: Implement.** One `wasmtime::Engine` with `Config::epoch_interruption(true)`, `cranelift_opt_level(Speed)`, `max_wasm_stack(1 MiB)`, `async_support(false)`; worker threads spawned with stack 8 MiB. One `Store<PluginState>` per plugin, `StoreLimitsBuilder::memory_size(limits.memory_bytes)`; `store.set_epoch_deadline(ms / 10)` before each call, counted when the call starts on its worker. A ticker thread calls `engine.increment_epoch()` every 10 ms. A heartbeat thread owns `Ping`→`Pong`. One reader thread decodes frames; one writer thread with a bounded channel (capacity 256) sends frames. Host imports from the plugin become `FromHost::Request`, answered by `ToHost::Reply` (the calling worker blocks on a per-request one-shot channel with the call's own deadline). Map traps: `Trap::Interrupt`→`Deadline`, `Trap::StackOverflow`→`StackOverflow`, memory-limit errors→`OutOfMemory`, others→`Trap`. Compile with `Component::new`; return `component.serialize()` bytes; reload with `unsafe { Component::deserialize(&engine, bytes) }` (bytes, never a file mapping).
- [ ] **Step 4:** tests PASS; `scripts/check-plugin-licences.sh` still passes.
- [ ] **Step 5: Commit** `Plugins: Wasmtime plugin host`.

---

### Task 6: Plugin store (`plugins.sqlite`) ⚠ shared files (engine `lib.rs`, engine `Cargo.toml`)

**Files:**
- Create: `crates/dhruva-engine/src/plugins/{mod.rs,store.rs}`, `crates/dhruva-engine/tests/plugin_store.rs`
- Modify: `crates/dhruva-engine/src/lib.rs` (`mod plugins;` and re-exports), `crates/dhruva-engine/Cargo.toml` (dep on `dhruva-plugin-protocol`)

**Interfaces — Produces:**
- `pub struct PluginStore` — opens `<data_dir>/plugins.sqlite` on its own `rusqlite::Connection` behind its own `Mutex` (never `core`).
- `pub struct InstalledPlugin { id: String, version: String, sha256: [u8; 32], key: Option<[u8; 32]>, source: InstallSource, on: bool, granted: Vec<Permission>, revoked: Vec<Permission>, memory_bytes: u64, storage_bytes: u64, licence: String, host: HostKind, notices_muted: bool }`; `pub enum HostKind { Gpl, Other }`
- Methods: `open(dir) -> Result<Self>`, `list() -> Vec<InstalledPlugin>`, `get(id)`, `upsert(&InstalledPlugin)`, `remove(id)` (keeps the key), `trusted_key(id) -> Option<[u8;32]>`, `set_trusted_key(id, key)`, `settings(id) -> Option<String>`, `set_settings(id, json)`, `layer_pref(plugin, layer) -> LayerPref { on: bool, opacity: f32 }`, `set_layer_pref(...)`, `strikes(id) -> Vec<i64>`, `add_strike(id, at_ms)`, `clear_strikes(id)`, `master_on() -> bool`, `set_master_on(bool)`, `internet_on() -> bool`, `set_internet_on(bool)`.

- [ ] **Step 1: Failing tests:** `store_round_trips_a_plugin`, `remove_keeps_trusted_key`, `layer_pref_defaults_on_full_opacity`, `master_and_internet_default_on`, `survives_reopen`, `bad_file_is_reported_not_panicking` (a non-SQLite `plugins.sqlite` → `Err`, and `Engine::open` in Task 7 then starts with plugins off and an error text).
- [ ] **Step 2:** FAIL. **Step 3:** implement with schema version 1 in `PRAGMA user_version`. **Step 4:** PASS.
- [ ] **Step 5: Commit** `Plugins: plugin store`.

---

### Task 7: Supervisor, launcher and untrusted-message checks ⚠ shared files (`engine.rs`, engine `Cargo.toml`)

**Files:**
- Create: `crates/dhruva-engine/src/plugins/{supervisor.rs,launcher.rs,validate.rs,engine_api.rs}`, `crates/dhruva-engine/tests/plugin_supervisor.rs`, `crates/dhruva-engine/tests/support/fake_host.rs`
- Modify: `crates/dhruva-engine/Cargo.toml` (optional dep `dhruva-plugin-host` behind feature `in-process-host`; enabled in `[dev-dependencies]` for tests)
- Modify: `crates/dhruva-engine/src/engine.rs` — only: a field `plugins: Option<Arc<PluginManager>>` in `Inner`, built at the end of `Engine::open` from new `EngineConfig` fields, shut down in `Drop for Inner`; `EngineEvent::Plugins(PluginEvent)` variant.

**Interfaces:**
- Consumes: Tasks 3, 5, 6.
- Produces:
  - `pub trait HostLauncher: Send + Sync { fn launch(&self, kind: HostKind) -> io::Result<HostConn>; fn kill(&self, kind: HostKind); fn exit_reason(&self, kind: HostKind) -> ExitReason; }`; `pub struct HostConn { pub stream: UnixStream, pub pid: Option<u32> }`; `pub enum ExitReason { Crashed, KilledBySystem, Unknown }`.
  - `pub struct ProcessLauncher { exe: PathBuf }` (Linux: `UnixStream::pair()`, child end dup'ed to fd 3 in `pre_exec`, `--fd 3`); `pub struct InProcessLauncher` (runs `dhruva_plugin_host::run` on threads; fallback C and tests; behind cargo feature `in-process-host`, the only engine→host-crate dependency).
  - `EngineConfig` gains `plugin_launcher: Option<Arc<dyn HostLauncher>>` (`None` = plugins unavailable, shown as "Plugin host not found") and `plugins_disabled: bool` (`--no-plugins`).
  - `pub enum PluginEvent { StateChanged { id: String }, PanelChanged { id: String, panel: String }, LayerChanged { id: String, layer: String }, Notice(NoticeView), DraftsChanged, HostRestarted { names: Vec<String> } }`
  - `pub enum PluginState { Off, Starting, Running, Stopped { reason: String }, TurnedOff { reason: String } }`
  - `validate::check(msg: &FromHost, owner_of: impl Fn(&PluginId) -> bool) -> Result<(), Invalid>` — finite numbers, ≤ 10,000 points per feature, `tree_depth ≤ 16`, ≤ 2,000 nodes, sizes in bounds, plugin id belongs to that host.
  - Supervisor rules exactly as spec §6.4 table and the Global Constraints numbers; strike only when exactly one plugin had a call running; `ExitReason::KilledBySystem` never a strike; `Unknown` and foreground system kills count to the unclear-deaths limit; heartbeat paused while the app is in the background (`Engine::set_foreground(bool)`).
  - Outgoing: one writer thread per host, bounded queue 256, coalescing `Event::Fix`, `ActiveRoute`, `ColourMode` per plugin; never blocks a caller (a full queue drops the oldest coalescable message, then refuses with `Busy`).

- [ ] **Step 1: Failing tests** in `tests/plugin_supervisor.rs`, using `fake_host` (a launcher whose `HostConn` end the test drives):
  - `host_death_with_one_running_plugin_gives_strike_and_names_it`
  - `host_death_with_two_running_plugins_gives_no_strike_and_names_both`
  - `three_strikes_in_ten_minutes_turn_plugin_off` (test clock)
  - `five_unclear_deaths_turn_all_plugins_off`
  - `system_kill_is_never_a_strike`
  - `restart_backoff_is_1_5_30_then_300_seconds`
  - `heartbeat_timeout_kills_and_restarts_in_foreground_only` (ping every 2 s; no answer in 10 s)
  - `host_over_memory_budget_is_killed_and_biggest_plugin_struck` (fake launcher reports memory over the §6.6 host budget; the plugin the host last reported as largest gets the strike)
  - `bad_message_kills_host_and_strikes_named_plugin`
  - `background_pause_is_not_a_fault` (Review Focus 5) — `set_foreground(false)`, host silent 60 s → no kill, no strike; anchor events keep coming.
  - `start_check_three_deaths_while_loading_starts_all_off`
  - `hostile_host_never_delays_anchor` (Review Focus 1) — arm the anchor watch with simulator fixes; the fake host sends: a 16 MiB+1 prefix, a 100,000-deep panel, NaN layer points, a request for a plugin it does not run, then stops reading for 30 s while the engine queues 10,000 fix events. Assert: every `EngineEvent::Anchor` arrives within 1.5 s of its tick, the host is killed and restarted, engine memory growth < 32 MiB.
  - `engine_never_blocks_when_host_stops_reading` — `Engine::push_fix` 100,000 times returns within 1 s total.
- [ ] **Step 2:** FAIL. **Step 3:** implement. The supervisor and readers run on their own threads; message handling that needs engine data reads snapshots published by `core` (an `ArcSwap`-style `Mutex<Arc<Snapshot>>` updated after each fix and route change, never held across host I/O). **Step 4:** PASS, plus the existing anchor tests.
- [ ] **Step 5: Commit** `Plugins: supervisor and untrusted host messages`.

---

### Task 8: Package checks and signatures ⚠ shared files (engine `Cargo.toml`)

**Files:**
- Modify: `crates/dhruva-engine/Cargo.toml` (`zip`, `sha2`, `ed25519-dalek`, `toml`, `semver`, `psl`)
- Create: `crates/dhruva-engine/src/plugins/package.rs`, `crates/dhruva-engine/tests/plugin_package.rs`, `crates/dhruva-engine/tests/fixtures/plugins/` (made by a test helper, not committed binaries), `scripts/pack-plugin.sh` (builds a `.dhruvaplugin` from a directory; signs with `minisign -E` when `-k key` is given)

**Interfaces — Produces:**
- `pub struct Manifest { id, name, version: semver::Version, api: semver::Version, author, licence: String, source: Option<String>, description, permissions: Vec<(Permission, String /* reason */)>, hosts: Vec<HostRule>, memory_bytes: u64, storage_bytes: u64, files: BTreeMap<String, [u8; 32]> }`
- `pub fn open_package(bytes: &[u8]) -> Result<Package, PackageError>` with `PackageError::{TooManyEntries, TooBig, PathEscape(String), Link(String), Duplicate(String), Unlisted(String), Missing(String), HashMismatch(String), BadManifest(String), ReservedId(String), ApiTooNew(Version), BadSignature, NotAPluginWasm}`
- `pub enum Signature { Signed { key: [u8; 32] }, Unsigned }`; `pub fn verify(pkg: &Package) -> Result<Signature, PackageError>` — minisign Ed25519 (`Ed` / `ED` prehashed) over `plugin.toml`.
- `pub enum Trust { New, SameKey, UnsignedUpdate, DifferentKey, Downgrade }`; `pub fn trust(store: &PluginStore, m: &Manifest, sig: &Signature) -> Trust`
- `pub fn is_gpl_compatible(spdx: &str) -> bool` — true for expressions satisfiable by: GPL-3.0-or-later, GPL-3.0-only, GPL-2.0-or-later, LGPL-2.1+/3.0, AGPL-3.0, MIT, BSD-2-Clause, BSD-3-Clause, Apache-2.0, ISC, Zlib, MPL-2.0, Unlicense, 0BSD; `LicenseRef-*` and unknown → false (decides `HostKind`).
- `HostRule` parsing: exact name, or `*.` + a name that is not a public suffix (use the `psl` crate).

- [ ] **Step 1: Failing tests** — one per `PackageError` variant (zip with 65 entries; 257 MiB unpacked; `../x`; a symlink entry; two `plugin.wasm`; an unlisted `extra.txt`; wrong sha256; id `org.dhruva.x`; name "Weather routing"; `api = "9.0.0"`; a flipped signature byte; a `.wasm` that is a core module, not a component), plus `signed_package_verifies`, `unsigned_package_is_unsigned`, `trust_same_key_update`, `trust_different_key`, `trust_downgrade_refused`, `wildcard_on_public_suffix_refused` (`*.com`, `*.co.uk`), `licence_kinds` (`MIT`→Gpl host, `LicenseRef-Proprietary`→Other).
- [ ] **Step 2:** FAIL. **Step 3:** implement with `zip` (no symlink following; reject entries with unix mode `S_IFLNK`), `sha2`, `ed25519-dalek`, `toml`, `semver`, `psl`. **Step 4:** PASS. **Step 5: Commit** `Plugins: package checks and signatures`.

---

### Task 9: Install, update, remove, compile cache ⚠ shared files (engine `Cargo.toml`)

**Files:**
- Modify: `crates/dhruva-engine/src/plugins/{mod.rs,engine_api.rs}`, `crates/dhruva-engine/Cargo.toml` (`hmac`, `getrandom`)
- Create: `crates/dhruva-engine/tests/plugin_install.rs`

**Interfaces — Produces** (`impl Engine`, in `plugins/engine_api.rs`):
- `pub fn plugin_inspect(&self, package: &[u8]) -> Result<InstallOffer>` — runs Task 8 checks; `InstallOffer { token: u64, manifest: Manifest, signature: Signature, trust: Trust, new_permissions: Vec<Permission>, new_hosts: Vec<HostRule>, position_and_network: bool }` (held ≤ 10 min, ≤ 4 at once).
- `pub fn plugin_install(&self, token: u64, turn_on: bool) -> Result<()>` — copies the package to `<data>/plugins/<id>/package.dhruvaplugin`, creates the data folder `<data>/plugins/<id>/data`, asks the host to compile, stores the compiled bytes in `<data>/plugins/<id>/compiled.bin` with an HMAC-SHA256 over (bytes, sha256, wasmtime version, CPU triple) keyed by `<data>/plugins/cache.key` (32 random bytes, created once, mode 0600).
- `pub fn plugin_remove(&self, id: &str) -> Result<()>`; `pub fn plugin_set_on(&self, id: &str, on: bool) -> Result<()>`; `pub fn plugins(&self) -> Vec<PluginInfo>`; `pub fn plugins_set_master(&self, on: bool)`; `pub fn plugin_revoke(&self, id: &str, p: Permission, revoked: bool) -> Result<()>`; `pub fn plugins_clear_compiled(&self)`.
- `PluginInfo { id, name, version, author, licence, signed: bool, key_fingerprint: Option<String> /* 8 hex groups of 4 */, state: PluginState, permissions: Vec<(Permission, String, bool /*granted*/ )>, memory_bytes, storage_used_bytes, storage_bytes, built_in: bool, host: HostKind, notices_muted: bool }`
- Built-in plugins: none in stage 4 (`range-rings` is a sample, not built in). `PluginInfo.built_in` is always `false` for now. No project signing key is made in this plan: who holds it is the user's decision, to be taken when the first built-in plugin ships (stage 5).

- [ ] **Step 1: Failing tests** (with `InProcessLauncher`, `range-rings.wasm` packed by `scripts/pack-plugin.sh` in a test helper):
  - `install_then_running_offers_layer`
  - `install_off_stays_off_after_restart`
  - `update_keeps_settings_and_asks_only_new` (Review Focus 3) — v1 running with `ring_step_nm = 2`; inspect v2 that adds `network`: `new_permissions == [Network]`; install: v1 unloaded before v2 loads; setting still 2.
  - `different_key_update_needs_trust_flag` — `Trust::DifferentKey`.
  - `remove_deletes_folder_and_keeps_key`
  - `tampered_compiled_cache_is_recompiled` — flip a byte in `compiled.bin`, restart: plugin runs, `compiled.bin` rewritten.
  - `host_death_during_compile_discards_cache`
  - `master_off_unloads_everything`
- [ ] **Step 2:** FAIL. **Step 3:** implement. **Step 4:** PASS. **Step 5: Commit** `Plugins: install, update and remove`.

---

### Task 10: Permissions and host services (log, settings, nav, routes, storage)

**Files:**
- Create: `crates/dhruva-engine/src/plugins/{perms.rs,services.rs}`, `crates/dhruva-engine/tests/plugin_services.rs`

**Interfaces — Produces:**
- `pub enum Permission { Position, RoutesRead, Notices, Propose, Files, Network }` (stage 5 adds `FieldsRead`, `ChartQuery`).
- `perms::allowed(store: &PluginStore, id: &str, p: Permission) -> bool` — granted and not revoked; called by the engine for **every** `Request` (the host's own check is only a second line).
- Service answers: `ReadFix` → latest fix from the snapshot (simulator fixes flagged `simulated: true`); `ReadRoutes`/`ReadRoute` → copies from the snapshot; `Log` → `log::info!` prefixed with the plugin id, ≤ 1 KiB per line, ≤ 100 lines/s; settings JSON validated against the plugin's schema (JSON Schema subset: types boolean, integer, number, string, enum, array of those; title, description, default, minimum, maximum, multipleOf; `x-unit` one of `nm, kn, deg_true, m, hPa, degC, h`) by `pub fn validate_settings(schema: &str, values: &str) -> Result<String /*normalised*/, String>`.
- Events to plugins: `Fix` (≤ 1/s, latest), `ActiveRoute`, `Follow`, `ColourMode`, `SettingsChanged`, `Paused`, `Resumed`, `DraftResult`.
- Storage: the data folder handed to the host as a preopen (Linux: fd; Android: per Task 1 result — fd, or engine-served file requests); quota enforced by the engine (on Linux checked by a 5 s du-style scan plus a hard stop on the next write request when over quota; if Task 1 item 8 failed on Android, the engine serves files and enforces exactly).

- [ ] **Step 1: Failing tests:** `request_without_permission_is_refused_even_if_host_allows` (fake host sends `ReadFix` for a plugin without `Position` → `HostError::NotAllowed`), `revoked_permission_refused`, `fix_events_coalesced_to_one_per_second`, `simulated_fix_is_marked`, `settings_validation_rejects_out_of_range_and_unknown_fields`, `settings_schema_over_64k_refused`, `log_rate_limited`, `storage_over_quota_refused`.
- [ ] **Step 2:** FAIL. **Step 3:** implement. **Step 4:** PASS. **Step 5: Commit** `Plugins: permissions and basic services`.

---

### Task 11: Panels and notices

**Files:**
- Create: `crates/dhruva-engine/src/plugins/{panels.rs,notices.rs}`, `crates/dhruva-engine/tests/plugin_panels.rs`

**Interfaces — Produces:**
- `UiKind` (protocol) variants, exactly the spec §9.7 set: `Column, Row, Section { title }, Divider, Text { text, style: TextStyle /* body|caption|heading|warning */ }, Value { label, number: f64, quantity: Quantity }, Facts { rows: Vec<(String, String)> }, Table { columns: Vec<String>, rows: Vec<Vec<String>> /* ≤ 500 rows */ }, Chart { kind: ChartKind /* line|bar */, x: Axis /* time|distance_nm */, series: Vec<Series> /* ≤ 4 series, ≤ 2,000 points */ }, Progress { job: Option<u64>, fraction: Option<f32>, text }, Status { level: Level, text }, Toggle { label, on }, Choice { label, options: Vec<String>, selected: u32 }, Number { label, value: f64, min, max, step, quantity, slider: bool }, TextField { label, value, max_len: u32 /* ≤ 1,000 */ }, DateTime { label, utc_ms: i64 }, Position { label, at: Option<LatLon> }, File { label, name: Option<String> }, Button { label, style: ButtonStyle /* normal|primary|danger */ }`. `Quantity` = `DistanceNm, SpeedKn, BearingDegTrue, DepthM, PressureHpa, TemperatureC, DurationH, Count`.
- `pub fn plugin_panel(&self, id: &str, panel: &str) -> Option<UiNode>`; `pub fn plugin_ui(&self, id: &str, panel: &str, node: &str, action: UiAction) -> Result<()>` (refused "plugin busy" when its queue is full).
- Panel change events to the app coalesced to ≤ 10/s per panel.
- `NoticeView { id: u64, plugin: String, plugin_name: String, title: String /* ≤ 80 chars */, text: String /* ≤ 300 */, level: Level, sound: bool /* false if muted or notices permission off */, folded: u32 }`; rate 1/min/plugin, extra folded into the next shown one's `folded`; `pub fn plugin_mute_notices(&self, id: &str, muted: bool)`.
- All text is stored as plain text; control characters stripped.

- [ ] **Step 1: Failing tests:** `panel_tree_stored_and_served`, `update_node_replaces_by_id`, `deep_panel_plugin_is_refused_and_struck` (uses `bad/deep-panel`), `panel_events_coalesced_to_ten_per_second`, `notice_flood_shows_one_per_minute_with_count` (uses `bad/notice-flood`: first notice shown, next shown after 60 s with `folded == 998`… via test clock), `muted_plugin_notice_has_no_sound`, `notice_text_truncated_and_control_chars_removed`.
- [ ] **Step 2–4:** FAIL, implement, PASS. **Step 5: Commit** `Plugins: panels and notices`.

---

### Task 12: Drafts queue ⚠ shared files (engine `lib.rs`)

**Files:**
- Create: `crates/dhruva-engine/src/drafts.rs`, `crates/dhruva-engine/tests/drafts.rs`
- Modify: `crates/dhruva-engine/src/lib.rs`

**Interfaces — Produces:**
- `pub enum DraftSource { Plugin(String) }` (stage 6 adds `Ai(String)`).
- `pub enum DraftData { NewRoute(Route), NewMarks(Vec<Waypoint>), NewTrack(Track) }` (stage 6 adds `ActivateRoute(Uuid)`, `ArmAnchor { at: LatLon, radius_m: f64 }`).
- `pub struct Draft { id: Uuid, source: DraftSource, source_name: String, data: DraftData, note: Option<String> /* plugin text, ≤ 300 chars, shown quoted */, summary: String /* engine-written */, created_ms: i64, hash: [u8; 32] }`
- Summary text, exactly: route → `New route "<name>", <n> legs, <len> nm` (len to 1 decimal); marks → `<n> new marks` (`1 new mark`); track → `New track "<name>", <len> nm`.
- `pub fn drafts(&self) -> Vec<Draft>`; `pub fn approve_draft(&self, id: Uuid, hash: [u8; 32]) -> Result<()>` — refuses with `InvalidInput("draft changed")` if hash differs, then calls `save_route` / `save_waypoint` / track save exactly as a user tap; `pub fn dismiss_draft(&self, id: Uuid) -> Result<()>`. Both send `DraftResult` to the plugin. Max 20 per source (the 21st is refused to the plugin), expire after 24 h, not persisted.
- Plugin `Propose` requests need `Permission::Propose`; never-kinds do not exist in the enum.

- [ ] **Step 1: Failing tests:** `proposal_is_summarised_by_engine_not_plugin`, `approve_saves_route_like_a_tap`, `approve_with_old_hash_refused`, `dismiss_tells_plugin`, `twenty_first_draft_refused`, `drafts_expire_after_24h`, `drafts_not_kept_over_restart`, `no_way_to_activate_or_arm_in_stage_4` (compile-time: the protocol has no such variant — a test that matches `DraftData` exhaustively), `turning_off_drops_drafts_layers_and_late_messages` (Review Focus 2: plugin with a running `spin-job`, a draft and a layer; `plugin_set_on(false)` → job cancelled, draft gone, layer gone; a late `SetLayer` from the host for it is dropped).
- [ ] **Step 2–4.** **Step 5: Commit** `Drafts: a queue of changes that wait for a yes`.

---

### Task 13: Network broker, user-picked files and jobs ⚠ shared files (engine `Cargo.toml`)

**Files:**
- Create: `crates/dhruva-engine/src/plugins/{net.rs,files.rs}`, `crates/dhruva-engine/tests/plugin_net.rs`
- Modify: `crates/dhruva-engine/Cargo.toml` (`ureq = { version = "3", default-features = false, features = ["rustls"] }`)

**Interfaces — Produces:**
- `FetchRequest { method: Get|Post, url: String, headers: Vec<(String,String)> /* ≤ 20, no Cookie/Host */, body: Vec<u8> /* ≤ 1 MiB */, to_file: Option<String> /* name in the data folder */ }` → `Reply::Fetched { status: u16, headers, body: Vec<u8> /* ≤ 4 MiB in memory */, file_bytes: Option<u64> }`.
- `pub trait Resolver: Send + Sync { fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<IpAddr>>; }` with the system resolver as default; `EngineConfig.test_resolver` (doc-hidden) for tests.
- `net::address_allowed(ip: IpAddr) -> bool` — false for loopback, unspecified, link-local, RFC 1918, `fc00::/7`, `100.64.0.0/10`, multicast, broadcast, documentation ranges, IPv4-mapped forms of these.
- Rules: HTTPS only unless the manifest host rule says `http`; connect to the checked IP (pinned); each redirect re-checked (host list + address), ≤ 5; no cookies, no env proxy; connect timeout 30 s, whole request 60 min for files (2 min in memory), 30 s with no bytes ends it; 4 at once per plugin; file downloads go to `<data>/plugins/<id>/data/<name>.part` then renamed; counted against the folder quota; the master "Plugins may use the internet" switch and the per-plugin `Network` revoke are checked at start and between chunks.
- Files: `PickFile` → `PluginEvent::PickFile { plugin, req, title, extensions }` to the app; `pub fn plugin_file_picked(&self, req: u64, path: Option<PathBuf>)` (Linux) / `plugin_file_picked_fd(req, fd)` (Android) — the engine opens it read-only and answers `Reply::File(FdIndex)` with the handle in the frame (`write_frame_with_fds`), or `Reply::Cancelled`.
- Jobs: `Progress` requests become a `Progress` node update in the plugin's panel; `pub fn plugin_cancel_job(&self, id: &str, job: u64)`.

- [ ] **Step 1: Failing tests** (a local HTTPS test server on 127.0.0.1 with a self-signed cert trusted only by the test config, reached via `test_resolver` mapping `tiles.example.org` → 127.0.0.1 **and** a test-only allow of that one address):
  - `unlisted_host_refused`, `loopback_and_private_refused` (resolver returns 127.0.0.1, 10.0.0.1, 192.168.1.1, fe80::1, 100.64.0.1, ::ffff:10.0.0.1 — all refused without the test allow), `redirect_to_unlisted_host_refused`, `redirect_to_private_address_refused`, `dns_answer_pinned` (resolver changes answer between check and connect → the checked address is used), `http_refused_unless_manifest_says_http`, `cookies_not_sent`, `fifth_concurrent_request_waits`, `download_counts_against_quota`, `switch_off_mid_download_cleans_up` (Review Focus 4), `picked_file_is_read_only_and_only_that_file`, `cancel_job_reaches_plugin_flag`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: network broker, picked files and jobs`.

---

### Task 14: Plugin vector layers in the engine

**Files:**
- Create: `crates/dhruva-engine/src/plugins/layers.rs`, `crates/dhruva-engine/tests/plugin_layers.rs`
- Modify: `crates/dhruva-s52/src/paint.rs` — add `pub fn paint_with_palette(list: &DrawList, palette: &[[u8; 4]], lib: &Library, mode: ColourMode, px_per_mm: f32, canvas: &mut Pixmap)`; `paint` becomes a call to it with the library's table. Add `pub fn plugin_palette(mode: ColourMode) -> Vec<[u8; 4]>` in a new `crates/dhruva-s52/src/plugin_palette.rs` (indices = `ColourRole` order: primary, secondary, muted, good, caution, danger, ramp0…ramp9).
- Do not change `render_tile_with_vectors`: the chart path never waits on plugin work. Add instead, in `plugins/engine_api.rs`, `pub fn render_tile_with_plugin_layers(&self, z: u8, x: u32, y: u32, mode: ColourMode, px_per_mm: f32) -> Result<Vec<u8>>`, which calls `render_tile_with_vectors` and then paints the plugin layers that are on, above it, with `paint_with_palette` (headless use and tests only).

**Interfaces — Produces:**
- `pub fn plugin_layers(&self) -> Vec<PluginLayerInfo>` (`{ plugin, layer, name, on, opacity, stopped: bool }`); `pub fn plugin_layer_tile(&self, plugin: &str, layer: &str, z: u8, x: u32, y: u32, px_per_mm: f32) -> Result<Option<Arc<Vec<u8>>>>` (a `DDL2` draw list whose colour ids index `plugin_palette`); `pub fn plugin_palette(&self, mode: ColourMode) -> Vec<u8>`; `pub fn set_plugin_layer(&self, plugin: &str, layer: &str, on: bool, opacity: f32) -> Result<()>` (opacity 0.1..=1.0).
- Night palette: every role a shade of red on black, none with G or B > R/4, none with R > 230.
- Opacity: each `Triangles.alpha` = `min(feature alpha, cap) × user opacity` with cap 128 (Day, Dusk) / 89 (Night); since lists are mode-free, build two variants and key the cache by `night: bool`.
- Cache: its own `DrawListCache` of 16 MiB (8 MiB on Android: `cfg(target_os = "android")`), key `(plugin, layer, data_version, tile, px_per_mm bits, night, opacity bits)`; never the chart cache; layer updates ≤ 1/s per layer (a faster `SetLayer` is held and the latest applied after the second).
- Spatial index: a per-layer grid bucket index at zoom 8 tiles; a tile query visits only overlapping buckets.
- Tiling runs on an engine plugin worker pool of 2 threads with a 500 ms budget per tile; over budget → `Ok(None)` and a log line.
- Symbols: `PluginSymbol` expanded to `Line`/`Triangles` items at 6 mm (arrow, barb, dot, cross, flag, boat); `S52(id)` passed as `Symbol` items.

- [ ] **Step 1: Failing tests:** `layer_tiles_contain_features_in_that_tile_only`, `huge_layer_is_refused_and_struck` (`bad/huge-layer`), `area_alpha_capped_day_and_night`, `user_opacity_applied`, `night_palette_has_no_white_or_blue`, `layer_update_never_touches_chart_cache` (vector-tile cache entry count and hit for a chart tile unchanged after 100 layer updates), `layer_updates_limited_to_one_per_second`, `headless_tile_includes_plugin_layer` (`render_tile_with_plugin_layers` pixel under a ring is the `primary` colour; `render_tile_with_vectors` output unchanged), `stopped_plugin_layer_kept_and_marked`, `turned_off_plugin_layer_removed`, `tile_over_budget_returns_none`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: vector layers drawn by the engine`.

---

### Task 15: Bridge, EngineApi and FakeEngineApi ⚠ shared files (`api.rs` + generated, `engine_api.dart`, `fake_engine_api.dart`, `engine_api_test.dart`, `app/rust/Cargo.toml`)

**Files:**
- Modify: `app/rust/src/api.rs` (DTOs and `DhruvaEngine` methods mirroring Tasks 9–14), generated files via codegen, `app/lib/engine/engine_api.dart`, `app/test/fakes/fake_engine_api.dart`, `app/test/engine_api_test.dart`
- Modify: `app/rust/Cargo.toml` (`dhruva-engine` with feature `in-process-host` only for Android fallback C if Task 1 failed; otherwise none)

**Interfaces — Produces** (Dart, on `EngineApi`):
- `List<PluginInfoDto> plugins()`, `Future<InstallOfferDto> pluginInspect(Uint8List package)`, `Future<void> pluginInstall(int token, {required bool turnOn})`, `Future<void> pluginRemove(String id)`, `void pluginSetOn(String id, bool on)`, `void pluginsSetMaster(bool on)`, `void pluginsSetInternet(bool on)`, `void pluginRevoke(String id, PermissionDto p, bool revoked)`, `void pluginMuteNotices(String id, bool muted)`, `String? pluginSettingsSchema(String id)`, `String pluginSettings(String id)`, `Future<void> pluginSetSettings(String id, String json)`, `UiNodeDto? pluginPanel(String id, String panel)`, `Future<void> pluginUi(String id, String panel, String node, UiActionDto a)`, `List<PluginLayerInfoDto> pluginLayers()`, `Future<Uint8List?> pluginLayerTile(String plugin, String layer, int z, int x, int y, double pxPerMm)`, `Uint8List pluginPalette(ColourModeDto mode)`, `void setPluginLayer(String plugin, String layer, bool on, double opacity)`, `List<DraftDto> drafts()`, `Future<void> approveDraft(String id, Uint8List hash)`, `void dismissDraft(String id)`, `void pluginFilePicked(int req, String? path)`, `void pluginCancelJob(String id, int job)`, `void setForeground(bool fg)`.
- `EngineEventDto` gains kind `plugins` with fields for each `PluginEvent`.
- `BridgeEngineApi.open` passes the host path: Linux `File(Platform.resolvedExecutable).parent/'lib'/'dhruva-plugin-host'`; Android per Task 19.

- [ ] **Step 1: Failing test** in `engine_api_test.dart`: `plugin calls round-trip through the fake` and a Rust test in `app/rust` `plugin_dtos_round_trip`.
- [ ] **Step 2–4.** Run `flutter_rust_bridge_codegen generate` in `app/`; `flutter analyze`; tests PASS.
- [ ] **Step 5: Commit** `Plugins: bridge and EngineApi`.

---

### Task 16: Settings → Plugins, install screen, settings pages ⚠ shared files (`settings_screen.dart`, `theme.dart`)

**Files:**
- Create: `app/lib/plugins/{plugins_screen.dart,install_screen.dart,plugin_settings_page.dart,schema_form.dart}`, tests `app/test/plugins_screen_test.dart`, `app/test/plugin_install_test.dart`, `app/test/plugin_settings_test.dart`
- Modify: `app/lib/settings/settings_screen.dart` (a "Plugins" row), `app/lib/theme.dart` (new `DhruvaSizes` fields: `panelWidth` 420/360, `draftStripMin` 56/40, `noticeMin` 48/40)

Copy (exact):
- Master switch: "Plugins"; internet switch: "Plugins may use the internet".
- States: "Running", "Off", "Stopped: <reason>", "Turned off: crashed 3 times. Turn on again?", "Plugin host not found", and on Android fallback C: "Plugins run inside the app on this device: a faulty plugin can stop the app".
- Unsigned warning title "Nobody vouches for this file"; body "This plugin is not signed. Install it only if you trust where it came from. It will be able to:" then the permission list. Different key: add "This is signed by a different author than the version you have."
- Position + network line: "It can send your boat's position to: <hosts>".
- Install screen switch "Turn on now" (on by default).
- File picking: Linux `file_selector`; Android SAF (`ACTION_OPEN_DOCUMENT`), read bytes into memory, `pluginInspect`.

- [ ] **Step 1: Failing widget tests** (each in Compact and Comfortable, Linux and Android density, Day and Night; Night pixels: no white):
  - `plugins list shows state, version, author and switch`
  - `master off greys every row`
  - `unsigned install shows warning and permissions before Install`
  - `update shows only new permissions`
  - `position and network line shown`
  - `settings page built from schema: number with nm unit, enum as choice, bool as switch; out of range shows error and does not save`
  - `tap targets at least 40 (48 Comfortable)`
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: settings, install and settings pages`.

---

### Task 17: Panels, Menu rows and the plugin chart layer ⚠ shared files (`chart_screen.dart`, `overlays.dart`, `chart_sheet.dart` from the "what shows on the chart" branch)

Needs `claude/auto-chart-groups-63ca0a` merged.

**Files:**
- Create: `app/lib/plugins/{panel_view.dart,panel_widgets.dart,plugin_layer.dart}`, tests `app/test/plugin_panel_test.dart`, `app/test/plugin_layer_test.dart`
- Modify: `app/lib/map/chart_screen.dart` (Menu rows after the built-in ones, one per plugin panel, by plugin name; `PluginLayer` widgets after `VectorChartLayer` and before the track layer; `setForeground` from `AppLifecycleState`), `app/lib/map/chart_sheet.dart` (Overlays: one row per plugin layer — switch, and an opacity slider 10–100% shown when on; "(stopped)" suffix)

Rules:
- `panel_view.dart` maps each `UiKind` to one widget reading `DhruvaSizes`/`DhruvaColors`; text shown with `Text` only (never markdown/links); numbers formatted by quantity in the user's units (bearings via the stage 3 magnetic setting when merged; else true). Panel opens beside the chart when width ≥ 2 × `panelWidth`, else as a bottom sheet (as `TideSidePanel`/`TidePanel`).
- `plugin_layer.dart` is a copy-by-composition of `VectorChartLayer`: same tile cache bounds, `VectorStyle` built from `pluginPalette(mode)` plus the S-52 symbols/atlas, keyed by plugin, layer, data version (from `LayerChanged`) and opacity.

- [ ] **Step 1: Failing tests:** `every UiKind renders in both sizes and Night without white`, `deep or large trees never reach the app` (fake returns a 2,000-node tree: renders lazily within 1 frame budget in test), `button tap sends pluginUi`, `progress shows Cancel for a job and calls pluginCancelJob`, `menu lists plugin panels below built-in rows`, `overlays row toggles layer and shows opacity`, `plugin layer paints above vector charts and below the track` (widget tree order), `stopped layer row says (stopped)`, `every plugin panel shows the plugin name` (stage 4 done-list, see Task 18).
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: panels, menu rows and chart layer`.

---

### Task 18: Drafts strip and notice banner ⚠ shared files (`chart_screen.dart`, `overlays.dart`)

**Files:**
- Create: `app/lib/plugins/{drafts_strip.dart,draft_sheet.dart,notice_banner.dart}`, `app/assets/sounds/notice.wav` (generated by `scripts/make-notice-sound.py`: two 0.15 s sine tones 660 Hz then 880 Hz at −18 dBFS, 44.1 kHz mono; self-made, CC0, noted in `app/assets/sounds/README.md`), tests `app/test/drafts_strip_test.dart`, `app/test/notice_banner_test.dart`
- Modify: `app/lib/map/overlays.dart` / the strips column in `chart_screen.dart` — drafts strip and notice banner go **below** every safety strip and the SIMULATOR banner; `app/pubspec.yaml` (asset)

Copy (exact): strip "<Plugin name> proposes: <summary> · Show"; sheet buttons "Approve" and "Dismiss"; plugin note shown as `“<note>” — <plugin name>`; notice banner "<Plugin name>: <title>" + text, "and <n> more" when folded.

Rules: the draft's route is drawn dashed in the `caution` role while the sheet is open; Approve sends the hash shown. Notice sound plays through the normal (not alarm) audio stream, never while `AlarmService` is sounding; muted plugins never play.

**Must (stage 4 done-list, coordinator 2026-12-22):** the app silences every plugin notice sound while a Dhruva alarm sounds (a notice sound already playing stops when the alarm starts; none starts while it sounds), and every notice banner and plugin panel carries the plugin's name. The engine caps notice level at Warning and never routes notices to the alarm path (Task 11); this item is the app half and each part has its own widget test.

- [ ] **Step 1: Failing tests:** `strip sits below anchor, GPS-off and SIMULATOR strips and never hides them` (all strips up at once, both sizes), `approve sends the shown hash`, `plugin note is quoted under its name`, `notice banner never uses the alarm screen`, `no notice sound while alarm sounds`, `alarm starting stops a notice sound that is playing`, `every notice banner shows the plugin name` (both sizes, folded and not), `muted plugin plays no sound`, `Night: no white` for both widgets. Task 17 adds `every plugin panel shows the plugin name`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: drafts strip and notice banner`.

---

### Task 19: Ship the host on Linux and Android ⚠ shared files (`AndroidManifest.xml`, `api.rs` + generated)

**Files:**
- Modify: `app/linux/CMakeLists.txt` — build `-p dhruva-plugin-host --bin dhruva-plugin-host` and install it to the bundle's `lib/` next to `libdhruva_bridge.so`
- Modify: `app/android/app/build.gradle.kts` — the cargo-ndk task also builds `-p dhruva-plugin-host --lib` (`libdhruva_plugin_host.so`) with `RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384`
- Create: `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/plugins/PluginHostService.kt` (`Apache-2.0 OR MIT`: it runs in the host process) and `PluginHostShim.kt` (GPL: it runs in the app process), and a host-process-safe `Application` per Task 1's finding
- Modify: `app/android/app/src/main/AndroidManifest.xml` — two services, `:pluginhost` and `:pluginhost2`, both `isolatedProcess="true" exported="false"`
- Modify: `crates/dhruva-plugin-host/src/lib.rs` — `#[no_mangle] extern "system" fn Java_org_dhruvanav_dhruva_plugins_PluginHostService_runHost(env, class, fd: jint)` (the `jni` crate is MIT/Apache)
- Modify: `app/rust/src/api.rs` — an `AndroidLauncher` (`HostLauncher`) calling `PluginHostShim.launch(kind): Int` / `kill(kind)` / `exitReason(kind)` through the shim chosen in Task 1
- Modify: `.github/workflows/flutter.yml` — an `android-emulator` job (API 29 and newest, x86_64; minimum is API 29 since 2026-12-22: Cranelift needs membarrier, which Android 8–9 lack or block) running `app/integration_test/plugins_test.dart`; `.github/workflows/release.yml` checks that the tarball contains `lib/dhruva-plugin-host` and the APK contains `libdhruva_plugin_host.so` for each ABI

- [ ] **Step 1: Failing integration test** `app/integration_test/plugins_test.dart`: install the packed `range-rings` from test assets, turn on, its layer appears in `pluginLayers()`; kill the host (`PluginHostShim.killForTest`) while the anchor watch is armed with the simulator: anchor events keep arriving and `HostRestarted` names no plugin as struck (system kill); Android: the host process has no network (`PluginHostShim.probeNetworkForTest` returns false).
- [ ] **Step 2:** CI run — FAIL. **Step 3:** implement. **Step 4:** CI PASS (Linux `flutter build linux`, `flutter build apk --debug`, emulator job). Ask the user to install the debug APK on their phone and confirm the range rings show and the anchor alarm still works with plugins on (send the APK with SendUserFile).
- [ ] **Step 5: Commit** `Plugins: ship the host on Linux and Android`.

---

### Task 20: Sample plugin end to end and the author guide

**Files:**
- Create: `docs/plugins/writing-a-plugin.md` (`Apache-2.0 OR MIT`): build with `wasm32-wasip2` + SDK, the manifest, permissions with reasons, packing and signing with `scripts/pack-plugin.sh` and `minisign -E`, the API version rule (0.x until stage 5 ends), what Dhruva promises authors and the "not legal advice" licence paragraph copied from spec §11.2–§11.5
- Create: `plugins/range-rings/plugin.toml` (id `org.example.range-rings` — not reserved; licence `MIT`)
- Modify: `README.md` — one line pointing to the guide

- [ ] **Step 1:** With the Linux build, install `range-rings`, set the mark and 3 rings of 1 nm, check the rings at Day and Night in Compact and Comfortable (screenshots via the run skill, sent to the coordinator).
- [ ] **Step 2:** Final checks: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, `scripts/check-plugin-licences.sh`, `scripts/build-plugins.sh`, in `app/`: `flutter analyze`, `dart format --set-exit-if-changed .`, `flutter test -j 1`; CI green including the emulator job.
- [ ] **Step 3: Commit** `Plugins: sample plugin and author guide`.

6. **A plugin notice arrives while a Dhruva alarm sounds, or tries to pass for one** — the alarm keeps the only sound, the notice banner is plainly a plugin's (its name, plugin styling, below every safety strip). On the stage 4 done-list. Tests in Task 11 (engine: level capped at Warning, no alarm path) and Task 18 (app: `no notice sound while alarm sounds`, `alarm starting stops a notice sound that is playing`, `every notice banner shows the plugin name`).

---

### Tasks 21–24: changes for the 1.0 API freeze (added 2026-12-22)

The user decided 1.0 ships the plugin system with the weather and routing plugins, and the plugin API (WIT) freezes at 1.0, after both have used it. The weather design (`docs/superpowers/specs/2026-12-22-weather-plugin-design.md` §6, branch `claude/stage5-design-2ff963`) and the routing design (`docs/superpowers/specs/2026-12-22-routing-plugin-design.md` §12, branch `claude/routing-design-4aa518`) list what stage 4 must still change. Rule from spec §7.1: after the freeze an existing enum, variant or record never changes, so every new **case** must land before it. These tasks run after Task 20; the routing design may add more.

**Required for whoever builds the real `chart-query` service (stage 5), ruled 2026-12-23:** a property test over random charts — ENC edges, coasts only the base map covers, islets and dangers smaller than a cell, boxes crossing 180°, and a range of `min-depth-m` and `clearance-m`. For every cell the safety mask calls `open` or `open-uncharted`, every segment lying inside that cell must not come back `land` or `shallow` from `check-segments` with the same options. Three review rounds of Task 22 each found a new way for the mask to be more optimistic than the segment check; text rules alone do not close that class, this test does. The Task 24 fake must pass the same property.

Not in stage 4 (stage 5 plan): G1 (fields and grids in parts across the host boundary — host and protocol, like `LayerPart`), G15 (field store budget). In 1.0 but not blocking the freeze tasks: G7 (Task 26). After 1.0, not planned here: G10 (timers and self-started jobs), G11 (one job on several instances), G12 (a plugin sets the chart time), G16 (servers the user adds), G19 (long jobs in the Android background).

### Task 21: New cases before the freeze (G2, G3, G6, G8, G18, G20) ⚠ shared files (`types.wit`, protocol `msg.rs`, `api.rs` + generated, panel renderer)

**Files:** `crates/dhruva-plugin-api/wit/types.wit`, `crates/dhruva-plugin-protocol/src/msg.rs`, the SDK, `crates/dhruva-engine/src/plugins/{perms.rs,panels.rs,validate.rs}`, `app/lib/plugins/` panel renderer and install screen, generated bridge code.

**Interfaces — Produces:**
- G2: `permission` gains `fields-read` and `chart-query`. The install screen shows them with their reasons; the engine grants and revokes them like any other, and answers their services `Unavailable` until stage 5 builds them.
- G3: `event-kind` gains `chart-time` and `fields-changed`. A plugin may ask for them; the engine sends neither in stage 4.
- G6: `quantity` gains `angle-rel-deg` (an angle relative to the boat's heading, shown with port/starboard, never converted to true or magnetic), `height-m`, `rain-mm-h`, `percent`, `speed-ms`. The app formats each in the user's units (m/s → kn if the user picked knots).
- G8: `ui-kind` gains `area { label, at: option<geo-box> }` and `ui-action` gains `set-area(geo-box)`. The app lets the user draw a box on the chart or type its corners (both sizes); lat ±90, lon −180…180, the box may cross 180°.
- G18: `ui-kind` gains `data-table { columns: list<string>, rows: list<list<cell>> }` with `variant cell { number(tuple<f64, quantity>), time(utc-ms), position(lat-lon), text(string) }` (≤ 500 rows, as `table`), and `data-chart` (as `chart` plus a `y: quantity`). `quantity` gains `time-utc` (a time of day, shown in the user's time zone), `duration-min`, `volume-l` (fuel) and `flow-l-h` (fuel use), the last two per routing §5.2 (power-boat mode). The app formats every cell in the user's units, position format and time zone.
- G20: the reserved `time-event` variant gains `field-replaced(string)` (the field id), in WIT and the protocol; sent in stage 5 to plugins that read that field.

- [ ] **Step 1: Failing tests:** protocol round-trip for every new case; `new_permissions_shown_and_grantable`; `fields_read_and_chart_query_answer_unavailable_in_stage_4`; `chart_time_wanted_but_never_sent`; widget tests `angle_rel_shows_port_starboard_never_true`, `every_new_quantity_formats_in_user_units`, `area_picker_sets_box_in_both_sizes`, `area_picker_crossing_180`, `data_table_cells_use_user_units_position_format_and_time_zone` (both sizes), `data_chart_y_axis_shows_its_quantity`, `time_utc_shown_in_local_zone`, `Night: no white` for the area picker, data table and data chart; protocol round-trip for `field-replaced`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: permissions, events, units and area picker for 1.0`.

### Task 22: Reserved interface shapes before they leave `@unstable` (G5 `fields`, G17 `chart-query`)

**Files:** `crates/dhruva-plugin-api/wit/reserved.wit` (the `fields` and `chart-query` interfaces), `docs/plugins/` notes.

**Interfaces — Produces** (WIT only; the store is stage 5): a fixed `field-quantity` enum with units (no strings), including mean wave direction (published by weather, read by routing §5.2); height or level (`height-m` above surface, `level-hpa`); a `dataset` id grouping the fields of one file; no publisher field (the engine stamps it); longitudes −180…180 with the antimeridian rule written down; `replace` and `remove` for a field; stated limits (fields per plugin, cells per grid, bytes per plugin) and the per-call size rule (calls over `MAX_HOST_MSG_BODY` are split by the host, G1).

G17, `chart-query` (WIT only; the service is stage 5), per routing §6.1 and §12.2: `check-segments(segments, options)` with `record check-options { min-depth-m: f64, clearance-m: f64 }`, returning per segment the class (`land`, `shallow`, `unknown`, `clear`) **and** `first-fail: option<lat-lon>`; `land-mask` replaced by a **safety mask** taking `min-depth-m` and returning two bits a cell (`open`, `land`, `check`); `safety-depth-m() -> f64` (the chart's S-52 safety depth). WIT docs state: worst class wins (land, shallow, unknown, clear); depths are chart datum, tide not added; land checks use the finest vector chart on the device, with its exact shapes; a coast covered only by the base map gets a 2 nm clearance and the result `unknown`, never `clear`; at most 10,000 segments and 4 million mask cells a call. Each segment runs along the **great circle** between its two points (routing sails great circles; a straight lat/lon line can be about 2.5 nm off on a 200 nm leg at 60°N); the service checks along that path, sampled finely enough that no land between samples is missed. The spec's chart-query section says the same.

- [ ] **Step 1:** WIT checks: `wasm-tools component wit` with `--features fields,chart-query` parses; a stub guest that publishes and reads a field, and one that checks segments and reads the safety depth, build. **Step 2:** review against weather §5.1, routing §4.1 and §6. **Step 3: Commit** `Plugins: fields and chart-query shapes for 1.0`.

### Task 23: Engine rules for 1.0 (G9, G14)

**Files:** `crates/dhruva-engine/src/plugins/{package.rs,net.rs}`, `crates/dhruva-engine/assets/plugin-keys/` (the project's public keys), tests in `plugin_package.rs` and `plugin_net.rs`.

- G9: a package with a reserved `org.dhruva.*` id installs from a file only when signed by one of the project keys the app ships; any other signer, or unsigned, is refused as now ("This name is kept for Dhruva's own plugins."). The shipped keys live in the repo as public keys only; a key can be marked revoked.
- G14: downloads to a file end only after 30 s with no bytes or 60 minutes in all (was 10 minutes). Replies kept in memory keep 2 minutes.

- [ ] **Step 1: Failing tests:** `reserved_id_signed_by_project_key_installs`, `reserved_id_other_key_refused`, `reserved_id_revoked_key_refused`, `slow_download_continues_past_ten_minutes` (test clock or a shrunk-limit hook), `download_ends_at_sixty_minutes`, `stall_still_ends_after_30_s`.
- [ ] **Step 2–4.** **Step 5: Commit** `Plugins: project-signed reserved ids, downloads for slow links`.

### Task 24: Test kit for plugin authors (G13)

**Files:** Create `crates/dhruva-plugin-testkit/` (`Apache-2.0 OR MIT`, not a workspace member like the SDK, checked by `scripts/check-plugin-licences.sh`).

**Interfaces — Produces:** run a plugin component in-process without the app (reuses the plugin host's runtime); fake `nav`, `routes`, `settings`, `fields` and `chart-query` (G17's shape; land, depth areas and dangers drawn from a small GeoJSON file); recorded network replies (a file of request → reply pairs; anything not recorded fails); checks on published layers, panels, notices and drafts; a fake clock.

- [ ] **Step 1: Failing tests:** `range-rings` runs under the kit and its layer has the expected rings; an unrecorded fetch fails clearly; a `bad/*` plugin's fault is reported, not a panic; a stub guest's `check-segments` across a GeoJSON island returns `land` with the first point on its shore. The fake `safety-mask` is never more optimistic than the fake `check-segments`: `mask_open_cells_never_check_land_or_shallow`, a property test over random GeoJSON charts (chart edges, base-map-only coasts, islets smaller than a cell, boxes crossing 180°, several depths and clearances): every segment inside an `open` or `open-uncharted` cell checks neither `land` nor `shallow`. The fake `check-segments` follows the great circle (sampled finely enough to miss no land): `long_high_latitude_leg_follows_great_circle_not_straight_line` — a ~200 nm leg near 60°N with a small island between the straight lat/lon line and the great circle; the great-circle side reports `land`, the other `clear`. **Step 2–4.** **Step 5: Commit** `Plugins: test kit for plugin authors`. Docs: one section in `docs/plugins/writing-a-plugin.md`.

### Task 25: Time-based layers (G4)

**Files:** a new WIT interface (`timed-layers`, `@since` 1.0), protocol, `crates/dhruva-engine/src/plugins/layers.rs`, the app's plugin layer and time bar.

**Interfaces — Produces:** `set-timed-layer(id, name, features: list<timed-feature>)` with `record timed-feature { feature, from-ms: s64, to-ms: s64 }`, sent in parts like `set-layer` and held to the same caps; the engine draws only the features whose range holds the chart time (now, when chart time is off) and adds the distinct `from-ms` times to the time bar's steps (capped, e.g. 500). Uses the chart-time engine work from stage 5 if it lands first; otherwise draws at now and the time-bar part waits for it.

- [ ] **Step 1: Failing tests:** `timed_layer_shows_only_features_at_chart_time`, `timed_layer_times_join_the_time_bar` (capped), `timed_layer_in_parts_counts_against_caps`, `bad_time_range_dropped_and_counted` (`to-ms < from-ms`, out of 1970–9999). **Step 2–4.** **Step 5: Commit** `Plugins: time-based layers`.

### Task 26: Route drafts with named points, notes and ETAs (G7)

**Files:** a new WIT interface (`route-drafts`, `@since` 1.0), protocol, `crates/dhruva-engine/src/drafts.rs`, `crates/dhruva-engine/src/model.rs` (route point note and ETA, if not already stored), the app's draft review sheet.

**Interfaces — Produces:** `propose-route(name, points: list<route-point>, note)` with `record route-point { at: lat-lon, name: option<string>, note: option<string>, eta-ms: option<s64> }` (routing §8.5: a multi-day trip's stops become named points). Same draft rules as Task 12: in memory, ≤ 20 per source, 24 h, the engine writes the summary, the hash covers what is shown, approval saves with fresh ids; names and notes go through `clean_name` and the length caps; ETAs range-checked (1970–9999) and may be absent; the existing `route-data` draft stays as it is. The review sheet shows each point's name, note and ETA (user's time zone), in both sizes and every colour mode.

- [ ] **Step 1: Failing tests:** `route_draft_keeps_point_names_notes_and_etas`, `route_draft_eta_out_of_range_refused`, `route_draft_hash_covers_names_notes_and_etas`, `old_route_data_draft_still_works`, widget `draft_sheet_shows_point_etas_in_local_time` (both sizes, Night: no white). **Step 2–4.** **Step 5: Commit** `Plugins: route drafts with named points and ETAs`.

### Task 27: Updates ask again for more memory or storage; the Android memory cap holds (before 1.0)

From the Task 20 review, ruled before 1.0 by the coordinator (2026-12-23). Consent rule: an update never gets more than the user agreed to without asking.

**Files:** `crates/dhruva-engine/src/plugins/install.rs` (the update comparison), the install screen (`app/lib/plugins/install_screen.dart`), `crates/dhruva-plugin-host` (Android limits), spec §6.2/§8.3, `docs/plugins/writing-a-plugin.md`.

**Interfaces — Produces:** the install offer's "what is new" covers every grant, not only permissions and hosts: a higher `memory` or `storage` limit, a new permission, a new host, or any other manifest field that widens what the plugin may do is listed as new and needs Install pressed again (an update with no widening still installs as today). The engine's test hooks that touch trust or the network (`PluginHooks.project_keys`, the `NetTest` hook) are compiled only for tests (a test-only cargo feature or `cfg(test)` plus a dev-dependency feature), never in a release build; CI builds the release configuration and checks the hooks are absent. A plugin built for an older interface version (a component that no longer links) is refused at load with "Rebuild this plugin for this Dhruva", never counted as a crash or a strike. Android: the 512 MiB per-plugin memory cap is enforced where the plugin runs (Wasmtime `StoreLimits` in the host, the same path as Linux) and tested; if a part of it cannot hold on Android, spec §6.2 says plainly what holds instead (per-plugin `StoreLimits`, the host's ¼-RAM check, the low-memory killer).

- [ ] **Step 1: Failing tests:** `update_raising_memory_asks_again`, `update_raising_storage_asks_again`, `update_with_no_widening_installs_without_asking`, `plugin_built_for_older_interface_says_rebuild_not_strike`, widget `update shows higher memory and storage as new` (both sizes, Night: no white), host `per_plugin_memory_cap_holds_on_android_config` (the Android `HostConfig` path, run on Linux). **Step 2–4.** **Step 5: Commit** `Plugins: updates ask again for more memory or storage`; update the guide to the new behaviour.

---

## Self-review notes

- Spec coverage: §6.1–6.7 → Tasks 5, 7, 9, 10, 14; §7 → Task 4; §8 → Tasks 8, 9, 16; §9.1–9.2 → Tasks 14, 17; §9.5 → Tasks 12, 18; §9.6 → Tasks 11, 18; §9.7 → Tasks 10, 11, 16, 17; §9.8 → Tasks 16–18; §10 → Tasks 10, 13; §11.6 → Tasks 2, 19; §13 spike → Task 1; §16 tests → spread as named; §9.3, §9.4, §7.5 → reserved WIT only (Task 4), per §12.
- Not in this plan by design (spec §12): field store and renderers, chart time and time bar, chart queries, time-based layers, activate-route and arm-anchor drafts, MCP exposure, catalogue.
