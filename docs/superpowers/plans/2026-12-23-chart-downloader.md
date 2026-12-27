<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Chart downloader Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A sailor picks a region in "Get charts" and Dhruva downloads,
checks and unpacks free charts (OpenSeaMap KAP or MBTiles, NOAA ENC, a
finer base map) into its own Charts folder, offline-safe and started only
by the user.

**Architecture:** A new crate `dhruva-download` holds the only HTTP client,
the source list, and the 7z/zip/MBTiles readers with their limits. The
engine's new `downloads` module runs one job at a time on its own thread
and commits through #81's staging rename. Dart shows screens through
`EngineApi`; a small Kotlin `dataSync` foreground service keeps the
process alive on Android. Alarm code is not touched.

**Tech Stack:** Rust (ureq 3 + rustls/ring + webpki-roots,
sevenz-rust2 =0.30.0, zip, rusqlite), flutter_rust_bridge 2.13, Flutter,
Kotlin.

**Spec:** `docs/superpowers/specs/2026-12-23-chart-downloader-design.md`
(read it first; it holds the why). Also read #81's
`docs/superpowers/specs/2026-12-23-android-chart-access-design.md` and
`crates/dhruva-engine/src/import.rs`.

## Global Constraints

- Keep patterns: a pattern without `/` matches the file name only; a
  pattern with `/` matches the whole path below the dropped top folder;
  `*` and `?` never cross `/`; `[0-9]` classes allowed.
- Bounding boxes are `[west, south, east, north]` degrees; `west > east`
  means the box crosses 180°.
- Every new file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`
  (`<!-- … -->` in Markdown/HTML, `#` in YAML/TOML).
- Only `dhruva-download` depends on an HTTP client. No network call runs
  unless a person tapped: Refresh list, open a pack's Download screen,
  Download, Resume, Check for updates. Nothing at start or on a timer.
- Alarms, the anchor watch, MOB, route following and chart drawing never
  call or wait on downloads.
- All URLs `https://`, except in tests, where `http://127.0.0.1` is
  allowed through a test-only constructor.
- `User-Agent: Dhruva/<CARGO_PKG_VERSION> (+https://github.com/sunayg/dhruva-nav)`.
  One connection, one job at a time.
- Free-space need = bytes left to download + unpacked bytes +
  `margin_bytes(unpacked)` (#81: max(5%, 200 MB)).
- Limits: entries ≤ 100,000; unpacked ≤ declared and ≤ `max_ratio` ×
  archive (default 10); each entry stopped at its declared size; LZMA
  dictionary / decoder memory ≤ 64 MB; names pass #81's name rules;
  symlinks, hard links and devices refused.
- Prefixes in the Charts folder: `.importing-` (#81 staging, cleaned at
  start), `.download-` (paused jobs, never cleaned at start),
  `.replaced-` (old edition during a swap, recovered at start). The
  catalog and `library_sets` skip all three.
- Updates never download on a metered network. Linux counts as unmetered.
- Units in names (`_bytes`, `_deg`, `_ms`). Plain English in UI text.
- Every screen in Compact and Comfortable (sizes from
  `DhruvaSizes.of(context)`) and Day/Dusk/Night; night has no white.
  Tap targets ≥ 40 px (48 in Comfortable).
- Rust: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`,
  `cargo test -p <crate>` for what changed. Flutter in `app/`:
  `flutter analyze`, `dart format`, `flutter test -j 1 <file>`.
- No builds in `/tmp`; target dirs and copies go to
  `~/.cache/dhruva-scratch/`. At most one local Android build in the whole
  plan (Task 11), then `./gradlew --stop`.
- Write the failing test first, then the code. Commit after each task
  with a "Downloads: …" subject and the attribution line.

## Review Focus

1. A pack whose server file is replaced between the size check and
   Download (new ETag): the job must restart from zero with the message,
   never splice two files. (Task 3, `if_range_mismatch_restarts`.)
2. An app restart with a paused job and a stale `.importing-` folder from
   that same job: the paused download must survive, the staging must go.
   (Task 6a, `start_keeps_download_removes_staging`.)
3. A user taps Download on a second pack while the first unpacks, and a
   folder import is open: the second waits in the queue; the import is
   refused only during commit. (Task 6a, `queue_and_import_slot`.)
4. Re-downloading the other form of a region (KAP after MBTiles) or a
   new edition: the folder ends all old or all new, never both forms.
   (Task 6b, `swap_killed_midway_recovers`.)
5. A broken newer source list fetched by Refresh: the old list stays and
   every screen still works. (Task 2, `broken_newer_list_ignored`.)

---

### Task 1: Shared name rules and folder prefixes

**Files:**
- Create: `crates/dhruva-core/src/names.rs`
- Modify: `crates/dhruva-core/src/lib.rs`, `crates/dhruva-engine/src/import.rs`,
  `crates/dhruva-charts/src/catalog.rs`, `crates/dhruva-engine/src/engine.rs`
  (`library_sets`, `remove_library_set`)
- Test: unit tests in `names.rs`; extend catalog and engine tests.

**Interfaces:**
- Produces (in `dhruva_core::names`):
  `pub const STAGING_PREFIX: &str = ".importing-"`,
  `pub const DOWNLOAD_PREFIX: &str = ".download-"`,
  `pub const REPLACED_PREFIX: &str = ".replaced-"`,
  `pub const RECORD_NAME: &str = ".dhruva-import"`,
  `pub fn part_safe(p: &str) -> bool`, `pub fn part_ok(p: &str) -> bool`,
  `pub fn rel_ok(rel: &str) -> bool` (same rules as today in `import.rs`),
  `pub fn is_work_dir(name: &str) -> bool` (true for any of the three
  prefixes).
- `import.rs` keeps `pub use dhruva_core::names::{STAGING_PREFIX, RECORD_NAME}`
  so existing callers compile unchanged.

- [ ] **Step 1: Failing tests** — `names::tests`: `rel_ok("a/b.kap")`,
  `!rel_ok("../x")`, `!rel_ok("/abs")`, `!rel_ok("a//b")`,
  `!part_ok(".download-1")`, `!part_ok(".replaced-1")`,
  `is_work_dir(".download-x")`. Catalog test
  `catalog_skips_download_and_replaced`: a KAP fixture copied under
  `.download-1/` and `.replaced-1/` is not catalogued; the same file at
  the top is. Engine test `library_sets_skip_work_dirs`.
- [ ] **Step 2: Run** `cargo test -p dhruva-core names` and the two
  tests — FAIL (not defined / catalogued).
- [ ] **Step 3: Implement** — move the rules; `is_own` covers all three
  prefixes and `RECORD_NAME`; catalog `walk` and the two engine functions
  use `is_work_dir`.
- [ ] **Step 4: Run** `cargo test -p dhruva-core -p dhruva-charts -p dhruva-engine import names catalog library` — PASS.
- [ ] **Step 5: Commit** "Downloads: shared name rules; catalog skips download folders".

### Task 2: `dhruva-download` crate and the source list

**Files:**
- Create: `crates/dhruva-download/{Cargo.toml,src/lib.rs,src/sources.rs}`,
  `data/chart-sources.json`, `tools/chart-sources/README.md`
- Modify: root `Cargo.toml` (member, workspace deps)
- Test: `crates/dhruva-download/tests/sources.rs`

**Interfaces:**
- Produces:
  ```rust
  pub enum Format { Kap, Mbtiles, S57, Shapefile, Pmtiles }
  pub enum ArchiveKind { SevenZ, Zip, None }
  pub struct Pack { pub id: String, pub name: String, pub url: String,
      pub bytes: u64, pub unpacked_bytes: u64, pub edition: Option<String>,
      pub bbox_deg: Option<[f64; 4]> /* w,s,e,n */, pub region: Option<String> }
  pub struct Source { pub id: String, pub name: String, pub publisher: String,
      pub home: String, pub format: Format, pub archive: ArchiveKind,
      pub official: bool, pub planning_only: bool, pub licence: String,
      pub licence_url: String, pub attribution: Option<String>,
      pub warning: Option<String>, pub keep: Vec<String>, pub max_ratio: u32,
      pub needs_reader: bool, pub rename: Vec<(String, String)>, pub packs: Vec<Pack> }
  pub struct SourceList { pub schema: u32, pub list_version: u32, pub sources: Vec<Source> }
  pub const SCHEMA: u32 = 1;
  pub fn bundled() -> SourceList;                 // include_str! of data/chart-sources.json
  pub fn parse(json: &str) -> Result<SourceList, ListError>;   // validates
  pub fn load(data_dir: &Path) -> SourceList;     // saved newer copy, else bundled
  pub fn accept_newer(data_dir: &Path, json: &str) -> Result<bool, ListError>; // true = saved
  pub const SAVED_NAME: &str = "chart-sources.json";
  ```
  `rename` maps a kept file's path stem to a new stem (extension kept),
  e.g. `("GSHHS_shp/f/GSHHS_f_L1", "basemap_full")`.
  `region` groups the KAP and MBTiles packs of one OpenSeaMap region
  (same value, e.g. `"osm-baltic"`); the app shows one row per region.
- Validation (`ListError::Invalid(String)` naming the field): every URL
  `https://`; ids `part_ok`; `max_ratio` 1–100 (default 10); unknown
  `schema` refused; duplicate ids refused.
- `data/chart-sources.json` content: OpenSeaMap KAP (`openseamap-kap`,
  7z, keep `["*.kap","info.txt"]`) and MBTiles (`openseamap-mbtiles`,
  archive none, keep `["*.mbtiles"]`) — one pack each for every file in
  the two server listings, sizes and dates as listed on 2026-12-23,
  leaving out `test` and the 2025 `LakeConstance` (Bodensee is the same
  lake); `edition` from the date; KAP `bytes`,
  `unpacked_bytes`, `edition` and `bbox_deg` from
  `tools/chart-sources/osm-kap-facts-2026-12-23.jsonl` (made by
  `osm_kap_facts.py` next to it). Where it has no box (Bodensee,
  Europa1, Lake_Balaton: KAP names are not tile names) or a box that is
  the whole width of the world (SouthPacificIslands, NorthWestPassage:
  the region crosses 180°, so min/max is wrong), use a hand-drawn
  region box (crossing boxes as `west > east`) and add
  `"bbox_approx": true` (an optional field on `Pack`). MBTiles packs:
  same box and edition, `unpacked_bytes` = bytes;
  `warning`: "OpenSeaMap is for use with other charts and cannot replace
  official charts.", attribution "© OpenStreetMap contributors,
  © OpenSeaMap". NOAA ENC (`noaa-enc`, zip, S57, official, public domain,
  keep `["*.000","*.0[0-9][0-9]","*.[1-9][0-9][0-9]","CATALOG.031","*.TXT","*.TIF"]`)
  with the CGD district packs (`01CGD_ENCs.zip` … `17CGD_ENCs.zip`, sizes
  from the ENC page) and state packs for coastal states. GSHHG
  (`gshhg`, zip, Shapefile, LGPL-3.0, one pack "World coastline, all
  levels", URL `https://www.soest.hawaii.edu/pwessel/gshhg/gshhg-shp-2.3.7.zip`,
  keep `GSHHS_shp/<r>/GSHHS_<r>_L1.{shp,shx,dbf,prj}` for r in c,l,i,h,f
  (written as separate patterns), `rename` each stem to
  `basemap_crude_10x10`, `basemap_low`, `basemap_medium`,
  `basemap_high`, `basemap_full`: the names the shapefile base-map
  reader (`catalog.rs` `SHP_STEMS`) looks for).
  Open Waters Seamap (`open-waters-seamap`, Pmtiles, `needs_reader: true`,
  no packs). Look up any size the listing lacks with `curl -sI`.
  `list_version: 1`.
- `tools/chart-sources/README.md`: how a maintainer refreshes sizes,
  dates and boxes (HEAD for size/date; `7z l` on a downloaded bundle for
  unpacked size; KAP `PLY/` lines for boxes). No script in this plan.

- [ ] **Step 1: Failing tests** — `bundled_parses` (≥ 25 OpenSeaMap
  regions, each with a KAP and an MBTiles pack sharing `region`);
  `http_url_refused`; `unknown_schema_refused`; `newer_list_wins`
  (`accept_newer` with `list_version: 2` → true, `load` returns it);
  `older_list_ignored` (→ false, file not written); `broken_newer_list_ignored`
  (bad JSON → `Err`, `load` still returns the bundled list);
  `duplicate_id_refused`; `bbox_crossing_180_allowed`
  (`[170, -20, -170, -10]` parses).
- [ ] **Step 2: Run** `cargo test -p dhruva-download --test sources` — FAIL.
- [ ] **Step 3: Implement** with serde; write the saved copy via a temp
  file and rename.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** "Downloads: source list as data, bundled copy".

### Task 3: HTTP: HEAD, resumable download, If-Range

**Files:**
- Create: `crates/dhruva-download/src/http.rs`,
  `crates/dhruva-download/tests/support/mod.rs` (test server),
  `crates/dhruva-download/tests/http.rs`

**Interfaces:**
- Produces:
  ```rust
  pub struct Client { /* ureq agent */ }
  impl Client {
      pub fn new() -> Client;                       // https only
      #[doc(hidden)] pub fn for_tests() -> Client;  // also http://127.0.0.1
      pub fn head(&self, url: &str) -> Result<Remote, NetError>;
      pub fn fetch_range(&self, url: &str, start: u64, len: u64) -> Result<Vec<u8>, NetError>;
      pub fn get_text(&self, url: &str, max_bytes: u64) -> Result<String, NetError>;
      pub fn download(&self, job: &mut JobRecord, part: &Path,
          stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<(), NetError>;
  }
  pub struct Remote { pub length: u64, pub etag: Option<String>, pub last_modified: Option<String> }
  #[derive(Serialize, Deserialize, Clone)]
  pub struct JobRecord { pub source_id: String, pub pack_id: String, pub url: String,
      pub length: u64, pub etag: Option<String>, pub last_modified: Option<String>,
      pub done_bytes: u64, pub unpacked_bytes: u64, pub update_of: Option<String> }
  pub enum NetError { NoInternet, Server { host: String, status: u16 },
      Changed, Stopped, Io(std::io::Error), NotHttps(String) }
  ```
- `download` appends to `part` from `job.done_bytes` with
  `Range: bytes=<done>-` and `If-Range: <etag or last_modified>`; 206 →
  append; 200 while `done_bytes > 0` → truncate, set `done_bytes = 0`,
  return `Err(Changed)` (the caller says "This pack changed on the
  server. Starting again." and re-checks). Sync and call `progress` at
  most every 250 ms; the caller persists `job` (Task 6) every 8 MB via
  the progress callback. Timeouts: connect 15 s, read 60 s → `NoInternet`.
  `stop` checked per 64 KiB → `Stopped`, part file kept.
- Test server (`support::Server::start(files)`): std `TcpListener` on
  127.0.0.1:0, HEAD/GET, `Range`, `If-Range`, ETag; knobs:
  `drop_after_bytes(n)`, `replace_file(path, bytes)` (new ETag),
  `status(path, code)`.

- [ ] **Step 1: Failing tests** — `head_reads_length_and_etag`;
  `download_whole_file`; `resume_after_drop` (drop at 300 KiB of 1 MiB →
  `NoInternet`, then resume → bytes equal the file);
  `if_range_mismatch_restarts` (download half, `replace_file`, resume →
  `Err(Changed)`, part truncated to 0, `done_bytes == 0`);
  `stop_keeps_part`; `server_404_named` (`Server{status:404}`);
  `https_only_in_new` (`Client::new().head("http://…")` → `NotHttps`);
  `no_server_is_no_internet` (closed port).
- [ ] **Step 2: Run** `cargo test -p dhruva-download --test http` — FAIL.
- [ ] **Step 3: Implement** with `ureq` 3 (`default-features = false`,
  features `rustls` with the `ring` provider and `webpki-roots` roots).
  Roots are bundled so no Android JNI set-up is needed.
- [ ] **Step 4: Run** — PASS. Also `cargo tree -p dhruva-download -e normal | grep -c openssl` → 0.
- [ ] **Step 5: Commit** "Downloads: resumable HTTP with If-Range".

### Task 4: Archive inspection before download (7z, zip)

**Files:**
- Create: `crates/dhruva-download/src/archive.rs`,
  `crates/dhruva-download/src/range_reader.rs`,
  `crates/dhruva-download/tests/support/archives.rs` (fixture builders),
  `crates/dhruva-download/tests/inspect.rs`

**Interfaces:**
- Consumes: `Client::fetch_range`, `Source`, `Pack`.
- Produces:
  ```rust
  pub struct Limits { pub max_entries: u64, pub max_ratio: u32, pub max_dict_bytes: u64 }
  impl Limits { pub fn for_source(s: &Source) -> Limits } // 100_000, s.max_ratio, 64 MiB
  pub struct Inspection { pub entries: u64, pub kept_entries: u64,
      pub unpacked_bytes: u64, pub kept_bytes: u64, pub top_folder: Option<String> }
  pub enum ArchiveError { TooManyEntries(u64), TooBig { unpacked_bytes: u64 },
      BadName(String), Link(String), DictTooBig(u64), Damaged(String),
      Truncated, Codec(String), Io(std::io::Error) }
  pub fn inspect<R: Read + Seek>(kind: ArchiveKind, r: R, archive_bytes: u64,
      keep: &[String], limits: &Limits) -> Result<Inspection, ArchiveError>;
  pub struct RangeReader<'a> { .. }   // Read + Seek over Client::fetch_range, 256 KiB blocks, ≤ 32 blocks cached
  impl<'a> RangeReader<'a> { pub fn new(c: &'a Client, url: &str, length: u64) -> Self }
  pub fn keep_matches(keep: &[String], rel: &str) -> bool; // glob on the path below the top folder
  ```
- A single top folder (OpenSeaMap) is dropped from every name before the
  name rule and `keep`. `kept_bytes` is what Task 5 writes; the
  free-space check uses it.
- `sevenz-rust2 = { version = "=0.30.0", default-features = false }`
  (its `ExtractLimits` sits behind the `util` feature; we do not use it
  and check every limit ourselves); open with
  `ArchiveReader::new_with_memory_limit` / `Archive::read_with_memory_limit`
  at `max_dict_bytes / 1024` KiB; walk entries with `for_each_entries`; zip via
  `zip` (`default-features = false, features = ["deflate"]`), central
  directory only.
- Fixture builders (dev-dependencies with the writers enabled):
  `seven_z(entries: &[(&str, &[u8])]) -> Vec<u8>`, `zip(entries) -> Vec<u8>`,
  `seven_z_symlink(name, target)`, `zip_symlink(name, target)`,
  `zeros_7z(n_bytes)` (a bomb: 50 MB of zeros).

- [ ] **Step 1: Failing tests** — `osm_layout_inspected` (top folder
  `OSM-…-20260525-0000/` with two `.kap` and `info.txt`; `top_folder`
  set, kept 3); `bomb_refused` (zeros 50 MB, ratio 10 → `TooBig`);
  `too_many_entries_refused` (limit lowered to 10, 11 entries);
  `escape_path_refused_7z` and `escape_path_refused_zip` (`../evil.kap`
  → `BadName("../evil.kap")`); `absolute_path_refused`;
  `symlink_refused` (both kinds → `Link`); `truncated_header_refused`
  (last 100 bytes cut → `Truncated` or `Damaged`, no panic);
  `random_bytes_never_panic` (200 random buffers, `catch_unwind` not
  triggered); `remote_inspect_reads_only_header` (test server, a 5 MB
  7z: `inspect` over `RangeReader` fetches < 1 MB, counted by the server).
- [ ] **Step 2: Run** `cargo test -p dhruva-download --test inspect` — FAIL.
- [ ] **Step 3: Implement.** Run decoder calls inside
  `std::panic::catch_unwind`; a panic → `Damaged(<archive name>)`.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** "Downloads: inspect 7z and zip headers with limits".

### Task 5: Unpacking into staging (and MBTiles check)

**Files:**
- Modify: `crates/dhruva-download/src/archive.rs`
- Create: `crates/dhruva-download/src/mbtiles_check.rs`,
  `crates/dhruva-download/tests/unpack.rs`

**Interfaces:**
- Consumes: `inspect`, `Limits`, `keep_matches`, `dhruva_core::names::rel_ok`.
- Produces:
  ```rust
  pub struct Unpacked { pub files: u64, pub bytes: u64, pub skipped: u64 }
  pub trait FileSink { fn create(&mut self, rel: &str) -> io::Result<Box<dyn Write>>; }
  pub struct DirSink { pub root: PathBuf }   // creates parents, refuses symlinked parents
  pub fn unpack<R: Read + Seek>(kind: ArchiveKind, r: R, archive_bytes: u64,
      keep: &[String], rename: &[(String, String)], limits: &Limits, sink: &mut dyn FileSink,
      stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Unpacked, ArchiveError>;
  pub fn check_mbtiles(path: &Path) -> Result<(), ArchiveError>; // opens read-only, reads metadata and one tile
  ```
  New `ArchiveError` variants: `Stopped`, `NoRoom { need_bytes: u64 }`.
- `unpack` runs `inspect` first; then writes each kept entry through a
  counting writer that fails past the entry's declared size; CRC
  mismatch → `Damaged(<entry>)`; write error with `StorageFull` or
  `ENOSPC` → `NoRoom`; other errors → `Io`. Whole call under
  `catch_unwind`.

- [ ] **Step 1: Failing tests** — `unpacks_kept_files_only` (OSM layout
  → files at `L10-….kap`, `info.txt`; a `readme.exe` skipped and
  counted); `crc_mismatch_is_damaged` (flip one byte in packed data);
  `truncated_body_fails` (cut the archive in the middle → `Truncated` or
  `Damaged`, sink holds no complete file named as written);
  `disk_full_is_no_room` (a `FileSink` whose writer returns
  `ErrorKind::StorageFull` after 1 MB); `stop_mid_unpack`;
  `entry_longer_than_declared_fails` (a handmade zip whose local header
  understates the size); `mbtiles_good_and_junk` (a valid tiny MBTiles
  made with rusqlite passes; random bytes → `Damaged`);
  `noaa_layout_keep` (zip `ENC_ROOT/US5CA12M/US5CA12M.000`, `.001`,
  `CATALOG.031`, `readme.html` → first three kept, path kept);
  `gshhg_rename` (zip with `GSHHS_shp/f/GSHHS_f_L1.shp/.shx/.dbf` and
  `GSHHS_shp/f/GSHHS_f_L2.shp` → `basemap_full.shp/.shx/.dbf` only).
- [ ] **Step 2: Run** `cargo test -p dhruva-download --test unpack` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** "Downloads: safe unpack into staging".

### Task 6a: Engine download jobs: lifecycle

**Files:**
- Create: `crates/dhruva-engine/src/downloads.rs`,
  `crates/dhruva-engine/tests/downloads.rs`
- Modify: `crates/dhruva-engine/{Cargo.toml,src/lib.rs,src/engine.rs}`
  (fields, `EngineEvent` and `EngineError` variants, start-up recovery
  next to `list_stale`; the `impl Engine` block for downloads lives in
  `downloads.rs`)

**Interfaces:**
- Consumes: everything in `dhruva-download`; `import::free_bytes`,
  `import::margin_bytes`; the engine's `rescan` and `import` locks.
- Produces (on `Engine`):
  ```rust
  pub fn chart_sources(&self) -> SourceList;
  pub fn refresh_chart_sources(&self) -> Result<bool>;          // network; true = newer list saved
  pub fn check_pack(&self, source_id: &str, pack_id: &str) -> Result<PackCheck>; // network: HEAD + header
  pub fn download_pack(&self, source_id: &str, pack_id: &str, metered: bool) -> Result<String>; // job id
  pub fn pause_download(&self, job_id: &str) -> Result<()>;
  pub fn resume_download(&self, job_id: &str, metered: bool) -> Result<()>;
  pub fn cancel_download(&self, job_id: &str) -> Result<()>;
  pub fn downloads(&self) -> Vec<DownloadJob>;
  pub fn installed_packs(&self) -> Vec<InstalledPack>;
  pub struct PackCheck { pub length: u64, pub unpacked_bytes: u64, pub free_bytes: u64,
      pub need_bytes: u64, pub fits: bool, pub dest_name: String, pub replaces: Option<String> }
  pub enum JobPhase { Queued, Downloading, Unpacking, Committing, Paused(PauseWhy), Done, Failed(String) }
  pub enum PauseWhy { User, NoInternet, Metered, Changed, Restarted, TimedOut, NoRoom }
  pub struct DownloadJob { pub id: String, pub source_id: String, pub pack_id: String,
      pub name: String, pub phase: JobPhase, pub done_bytes: u64, pub total_bytes: u64 }
  pub struct InstalledPack { pub folder: PathBuf, pub source_id: String, pub pack_id: String,
      pub edition: Option<String>, pub attribution: Option<String>, pub licence: String }
  ```
  `EngineEvent::Download(DownloadJob)` on every phase change and at most
  every 250 ms of progress; `ChartsChanged` after a commit. New
  `EngineError` variants: `NoInternet`, `Server(String)`,
  `NoRoom { need_bytes: u64, free_bytes: u64 }`, `BadArchive(String)`.
- Rules:
  - Folders: job in `<lib>/.download-<id>/` with `job.json` (the
    `JobRecord` plus `source_id`, `pack_id`, `phase`, `dest_name`) and
    `pack.part`; staging `.importing-<id>`; folder name
    `"<source name> <region or pack name>"` (e.g. "OpenSeaMap Baltic";
    the KAP and MBTiles forms share it). Target: the first of
    `library_dirs`; none → `InvalidInput`.
  - One worker thread; FIFO queue; `download_pack` returns at once.
    Persist `job.json` (temp file + rename + sync) every 8 MB and on
    every phase change.
  - At `open`, before the first scan: each `.download-<id>` becomes a
    job in `Paused(Restarted)` (its `.importing-<id>` is removed by #81's
    clean-up as today), except a job whose phase is `Committing`, which
    is recovered as in Task 6b. Never auto-resume.
  - Commit of a new folder: take `rescan`, then the `import` slot (if an
    import is open, wait 1 s and retry up to 10 min, then
    `Failed("A chart import is running")`); write the record; rename
    staging to `<lib>/<dest_name>`; sync; release; rescan. Record
    (`.dhruva-import`, new fields optional so #81 still reads it):
    `source = "download:<source_id>/<pack_id>"`, `etag`,
    `last_modified`, `length`, `edition`, `attribution`, `licence`.
  - MBTiles packs: `check_mbtiles(pack.part)`, then the file goes into
    staging as `<pack id>.mbtiles`.
  - Archive deleted after a good commit; kept after `NoRoom` during
    unpack (`Paused(NoRoom)`; Resume retries the unpack only); deleted
    after `Damaged` (`Failed`).

- [ ] **Step 1: Failing tests** (test server from Task 3, shared through
  a `dhruva-download` feature `test-server`; engine opened with a temp
  library dir and a fake free-space function) — `download_commits_pack`
  (KAP 7z fixture → folder with KAPs, record fields, `ChartsChanged`,
  catalog holds the charts, `.download-*` gone); `mbtiles_pack_commits`;
  `gshhg_pack_is_base_map` (GSHHG-layout zip → catalog has a shapefile
  base map); `check_pack_needs_and_fits` (need = left + unpacked +
  margin; short → `fits == false`, `download_pack` → `NoRoom`);
  `start_keeps_download_removes_staging`; `pause_and_resume_across_restart`;
  `cancel_removes_everything`; `changed_on_server_restarts`
  (`Paused(Changed)`, done 0); `queue_and_import_slot` (two packs queue;
  an `import_plan` opened while job 1 downloads succeeds; the job waits
  while it is open and commits after `import_abort`);
  `damaged_archive_fails_and_deletes`; `no_room_during_unpack_keeps_archive`.
- [ ] **Step 2: Run** `cargo test -p dhruva-engine --test downloads` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — PASS; `cargo clippy --workspace -- -D warnings`.
- [ ] **Step 5: Commit** "Downloads: engine jobs, queue and commit".

**After Task 6a:** push the branch and start CI on it by hand
(`gh workflow run rust.yml --ref <branch>`; CI runs on PRs and main
only).

### Task 6b: Engine: editions, swap, metered rules

**Files:**
- Modify: `crates/dhruva-engine/src/downloads.rs`, `crates/dhruva-engine/src/engine.rs`
- Test: `crates/dhruva-engine/tests/downloads_swap.rs`

**Interfaces:**
- Produces:
  ```rust
  pub fn check_updates(&self) -> Result<Vec<PackUpdate>>;   // network: one HEAD per installed pack
  pub fn set_metered(&self, metered: bool);                  // the app reports network changes
  pub struct PackUpdate { pub pack: InstalledPack, pub newer: bool, pub length: u64 }
  ```
  New `EngineError::MeteredUpdate`.
- Rules:
  - A download whose `dest_name` folder exists (new edition, or the
    other form of the region) is a swap: write `phase: Committing` and
    `dest_name` to `job.json` and sync; rename the old folder to
    `.replaced-<id>`; rename staging to `dest_name`; sync the library
    folder; delete `.replaced-<id>`; only then delete `.download-<id>`.
  - Recovery at `open` for a job in `Committing`: if `dest_name` exists,
    delete `.replaced-<id>` (if any), `.importing-<id>` and
    `.download-<id>`; else if `.replaced-<id>` exists, rename it back to
    `dest_name`, then delete the rest (the job shows
    `Failed("Stopped while replacing; your old charts are back")`).
  - `newer` = HEAD `etag`, `last_modified` or length differs from the
    record.
  - `download_pack(.., metered: true)` for a pack that is installed →
    `Err(MeteredUpdate)`. `set_metered(true)` while any job downloads →
    `Paused(Metered)`; Resume with `metered: true` continues a first
    download; an update stays refused.
- [ ] **Step 1: Failing tests** — `new_edition_swaps`;
  `other_form_replaces_folder` (MBTiles then KAP of the same region: one
  folder, KAP files only); `swap_killed_midway_recovers` (two cases:
  stopped after the first rename → old folder back; after the second →
  new folder kept, `.replaced-*` gone); `check_updates_detects_change`;
  `metered_update_refused`; `metered_change_pauses_job`.
- [ ] **Step 2–4:** run `cargo test -p dhruva-engine --test downloads_swap`,
  implement, run.
- [ ] **Step 5: Commit** "Downloads: new editions swap in safely".

### Task 6c: Safety works with no network

**Files:**
- Create: `crates/dhruva-engine/tests/no_network_in_safety.rs`
- Test-only; product code changes only if a test fails.

- [ ] **Step 1: Tests** — `safety_code_has_no_network` (reads
  `src/anchor.rs`, `src/follow.rs`, `src/mob.rs`, `src/position.rs`,
  `src/signal.rs`, `src/safety_store.rs` with `include_str!`; none
  contains `downloads`, `dhruva_download` or `ureq`);
  `anchor_alarm_while_download_fails` (Boat GPS device armed through the
  simulator, a download to a closed port fails with `NoInternet`, a drag
  outside the radius still raises the alarm);
  `route_follow_while_downloading` (a route followed while a test-server
  download is paused mid-way and the server is stopped: follow status
  updates on each fix); `engine_opens_offline` (open with `.download-*`
  jobs present and no server: charts load, jobs show `Paused(Restarted)`).
- [ ] **Step 2: Run** `cargo test -p dhruva-engine --test no_network_in_safety` — PASS
  (if one fails, fix the product code, not the test).
- [ ] **Step 3: Commit** "Downloads: tests that safety needs no network".

### Task 7: Bridge and Dart API

**Files:**
- Modify: `app/rust/src/api.rs`, `app/rust/Cargo.toml`,
  `app/lib/engine/engine_api.dart`, `app/test/fakes/fake_engine_api.dart`
- Generate: `app/lib/src/rust/` (`flutter_rust_bridge_codegen generate` in `app/`)
- Test: `app/rust` unit tests; `app/test/engine_api_test.dart`

**Interfaces:**
- Produces DTOs mirroring Task 6 (`SourceDto`, `PackDto`, `PackCheckDto`,
  `DownloadJobDto`, `JobPhaseDto`, `InstalledPackDto`, `PackUpdateDto`),
  `EngineEventKind::Download` with `download: Option<DownloadJobDto>`,
  `BridgeErrorKind::{NoInternet, ServerError, NoRoom, BadArchive, MeteredUpdate}`.
  Dart `EngineApi`: `chartSources()`, `refreshChartSources()`,
  `checkPack(sourceId, packId)`, `downloadPack(sourceId, packId, {required bool metered})`,
  `pauseDownload(id)`, `resumeDownload(id, {required bool metered})`,
  `cancelDownload(id)`, `downloads()`, `installedPacks()`,
  `checkUpdates()`, `setMetered(bool)`. `FakeEngineApi` keeps scripted
  answers and records calls; `emitDownload(DownloadJobDto)`.
- [ ] **Step 1: Failing tests** — bridge: `download_event_maps`,
  `error_kinds_map`; Dart: `fake_records_download_calls`.
- [ ] **Step 2–4:** run, implement, run (`cargo test -p dhruva_bridge`,
  `flutter test -j 1 test/engine_api_test.dart`).
- [ ] **Step 5: Commit** "Downloads: bridge and EngineApi".

### Task 8: Get charts screen (map, list, Download screen)

**Files:**
- Create: `app/lib/downloads/get_charts_screen.dart`,
  `app/lib/downloads/pack_map.dart`, `app/lib/downloads/download_screen.dart`,
  `app/lib/downloads/downloads_controller.dart`, `app/lib/downloads/network_state.dart`
- Modify: `app/lib/theme.dart` (`packOutline`, `packOutlineSelected`
  line widths; `mapPreviewHeight` — Comfortable/Compact values),
  `app/lib/settings/settings_screen.dart` ("Get charts" button, filled,
  before "Import a folder"; on Linux too), `app/lib/map/chart_sheet.dart`
  (the "No charts here" line gains a "Get charts" button)
- Test: `app/test/get_charts_test.dart`, `app/test/download_screen_test.dart`

**Interfaces:**
- Consumes: Task 7 `EngineApi`.
- Produces: `DownloadsController extends ChangeNotifier` (jobs from
  `downloads()` + `Download` events; `start`, `pause`, `resume`,
  `cancel`); `NetworkState` abstract (`Future<bool> metered()`,
  `Stream<bool> meteredChanges`) with `FakeNetworkState` in
  `app/test/fakes/`; `GetChartsScreen(api, controller, network)` with a
  three-way segmented control Map / List / Downloads (n).
- Screens match the approved mocks A, B, C, C2, G
  (`/tmp/claude-1000/s/188343944391/scratchpad/dhruva-chart-downloader-mocks-36.html`;
  copy kept as `docs/superpowers/specs/2026-12-23-chart-downloader-mocks.html`):
  one row per region (KAP and MBTiles share `region`); labels as chips;
  Download screen shows the form choice (Smaller download · KAP
  preselected / Single file · MBTiles), download size, size after
  unpacking, free space, edition, licence, saved-to folder, the warning
  quote, "Uninstalling Dhruva deletes downloaded charts." On a metered
  network: "You are on mobile data. This uses <size> of data." with
  "Use mobile data" / "Wait for Wi-Fi". Short of space: Download off and
  "Needs <n> more space." Offline (`NoInternet` from `checkPack`): the
  list's saved sizes and "No internet." The map uses `flutter_map` with
  the built-in base map tiles and draws `bbox_deg` rectangles; packs
  under the centre listed smallest first.
- [ ] **Step 1: Failing tests** (each in Compact and Comfortable, Day,
  Dusk, Night; also as Linux): `list_shows_regions_and_labels`;
  `open_pack_checks_size_once` (fake records one `checkPack`);
  `form_choice_switches_sizes`; `no_room_disables_download`;
  `metered_warning_and_choice`; `offline_shows_saved_list`;
  `night_has_no_white`; `tap_targets_min_size`;
  `settings_has_get_charts`; `empty_map_offers_get_charts`;
  `pack_crossing_180_drawn_and_listed` (box `[170,-20,-170,-10]`: one
  outline across the date line; centre at 179.5 E and at 179.5 W both
  list it).
- [ ] **Step 2–4:** run, implement, run `flutter test -j 1` on the two
  files plus `settings_test.dart`, `chart_sheet_test.dart`.
- [ ] **Step 5: Commit** "Downloads: Get charts and Download screens".

### Task 9: Downloads list, result, updates, credit line

**Files:**
- Create: `app/lib/downloads/downloads_list.dart`,
  `app/lib/downloads/download_result.dart`, `app/lib/downloads/updates_list.dart`
- Modify: `app/lib/map/chart_screen.dart` (credit line),
  `app/lib/downloads/get_charts_screen.dart`,
  `app/lib/settings/settings_screen.dart` (a set whose `source` starts
  with `download:` shows "Downloaded · <source name>" and an Update that
  opens Get charts' updates, never #81's picker)
- Test: `app/test/downloads_list_test.dart`, `app/test/pack_credit_test.dart`

**Interfaces:**
- Consumes: Task 8 controller; `installedPacks()`, `checkUpdates()`.
- Screens per mocks D, D2, E, F, H: progress with bytes, speed, time
  left; Pause / Resume / Cancel (Cancel asks once); queued rows with
  Remove; paused-why lines ("Connection lost", "Waiting for Wi-Fi",
  "Paused after restart", "This pack changed on the server. Starting
  again.", "Paused by Android after 6 hours. Tap Resume."); failed rows
  name the file and offer "Download again" / "Unpack again" / Discard;
  Done with charts added, skipped, unreadable and "Show on chart";
  Updates list with "Update · <size>" or, metered, "Update on Wi-Fi"
  (off) and the line "Updates download on Wi-Fi only." Credit line:
  bottom-left of the chart, small, from `installedPacks()` attribution of
  any pack whose folder has a chart drawn in view (use the existing
  view-coverage folders), joined with " · ".
- [ ] **Step 1: Failing tests** (both sizes, three modes):
  `progress_and_pause_resume`; `cancel_asks_first`;
  `paused_reasons_shown`; `failed_names_file`; `done_shows_counts`;
  `updates_wifi_only`; `credit_line_when_pack_in_view`;
  `no_credit_line_without_pack`; `night_has_no_white`;
  `downloaded_set_not_picker_update` (settings: a downloaded set shows
  "Downloaded · OpenSeaMap" and its Update opens Get charts; an
  imported set still opens the picker).
- [ ] **Step 2–4:** run, implement, run.
- [ ] **Step 5: Commit** "Downloads: progress, results, updates, credit line".

### Task 10: Android service, metered flag, Linux Charts folder

**Files:**
- Create: `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/ChartDownloadService.kt`,
  `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/NetworkInfo.kt`,
  `app/lib/downloads/download_service.dart`
- Modify: `app/android/app/src/main/AndroidManifest.xml` (`INTERNET`,
  `ACCESS_NETWORK_STATE`, `FOREGROUND_SERVICE_DATA_SYNC`, the service with
  `foregroundServiceType="dataSync"`), `MainActivity.kt` (register the
  channel `org.dhruvanav.dhruva/downloads`), `app/lib/main.dart`
  (Linux: create `<dataDir>/Charts` and pass it as `libraryDirs`),
  `app/test/android_manifest_test.dart`
- Test: `app/test/download_service_test.dart`, manifest test.

**Interfaces:**
- Channel methods: `start(title)`, `update(title, text, percent)`,
  `stop()`, `isMetered() -> bool`; callbacks to Dart: `action` with
  `"pause"`/`"cancel"`, `timeout`, `meteredChanged(bool)`.
- `DownloadService` (Dart) starts the service only from a user action
  (Download, Resume, a notification action) and keeps it running while
  any job is Queued, Downloading, Unpacking or Committing, so job 2
  never needs a start from the background (Android 12+ refuses that).
  It stops when every job is paused, done or failed. On `timeout`
  pauses the job (`PauseWhy.TimedOut` via `pauseDownload`). Linux:
  a no-op service and `NetworkState` that always says unmetered.
- The service is separate from `flutter_foreground_task` (the anchor
  watch's service is not touched). On API 35 `onTimeout` calls back and
  `stopSelf()`. Notification channel "Chart downloads", low importance,
  ongoing, with Pause and Cancel actions.
- [ ] **Step 1: Failing tests** — manifest: `has_internet_and_datasync`,
  `anchor_service_unchanged`; Dart: `service_follows_jobs` (fake
  channel), `service_kept_between_queued_jobs` (job 1 done, job 2
  queued → no stop, no second start), `timeout_pauses_job`, `metered_changes_reach_engine`,
  `linux_library_dir_created` (main helper as a pure function).
- [ ] **Step 2–4:** run, implement, run.
- [ ] **Step 5: Commit** "Downloads: Android foreground service and network state".

### Task 11: Docs, CI guard, one Android build

**Files:**
- Modify: `docs/user/charts.md` ("Get charts" section: sources, labels,
  planning only, mobile data, uninstall deletes), `CLAUDE.md` (network
  rule: "allowed only in `dhruva-download`, per the chart downloader
  design"), `.github/workflows/rust.yml` (step: `cargo tree -i ureq -e normal --workspace`
  prints `dhruva-download` as the only direct dependent; fail otherwise),
  `docs/superpowers/specs/2026-12-23-chart-downloader-design.md`
  (deviations below), `docs/superpowers/specs/2026-12-23-publishing-plan.md`
  (INTERNET permission note: data safety still "no data collected";
  privacy policy line).
- Add: `docs/superpowers/specs/2026-12-23-chart-downloader-mocks.html`.
- [ ] **Step 1:** Write the docs and the CI step.
- [ ] **Step 2:** One local Android build: `cd app && flutter build apk --debug`
  (target dir under `~/.cache/dhruva-scratch/`), then
  `cd android && ./gradlew --stop`. Expected: build succeeds.
- [ ] **Step 3: Commit** "Downloads: user guide, network rule, CI guard".

## Deviations from the design (recorded in Task 11)

- The Android service is its own small `dataSync` service, not an extra
  type on the anchor watch's `flutter_foreground_task` service: it keeps
  the download away from alarm code.
- Linux always has `<data dir>/Charts` as a library folder; no "Change"
  target folder in Release 0.
- Linux counts as unmetered (no NetworkManager query).
- TLS roots are bundled (`webpki-roots`, CDLA-Permissive-2.0, a
  permissive data licence) instead of the system store: no Android JNI
  set-up. The notice goes in the app's licences page.
- GSHHG files are renamed on unpack to the OpenCPN base-map names the
  shapefile reader already knows.
- Name rules move to `dhruva-core::names` so the download crate and the
  import share them.
