// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading big files through `storage`: the engine with the real plugin host
//! (in this process) and the real `storage-ops` guest, which reads a 20 MB
//! and a 100 MB file in 1 MiB parts and returns a checksum of each.
//!
//! A forecast file is about 5 to 20 MB; 100 MB is 20 MB times 5, a safety
//! factor. Reading part by part keeps the plugin inside its 128 MiB memory
//! cap (reading a file whole would not). It depends on the machine, so it is
//! `#[ignore]`d and asserts no time; it prints the speed and checks the
//! checksums. Needs `scripts/build-plugins.sh` first. Run it in release:
//!
//! ```text
//! cargo test --release -p dhruva-engine --features test-hooks \
//!     --test perf_storage -- --ignored --nocapture
//! ```
//!
//! The files are made in a scratch folder under `~/.cache/dhruva-scratch/plugins/`
//! (or `DHRUVA_SCRATCH`), not in `/tmp`, which is RAM.

#![cfg(feature = "test-hooks")]

mod common;

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::{PluginCode, PluginHooks, PluginState};
use dhruva_engine::{Engine, HostKind, InstallSource, InstalledPlugin, PluginStore};

const ID: &str = "org.example.perf";

struct WasmCode(Vec<u8>);

impl PluginCode for WasmCode {
    fn wasm(&self, _id: &str) -> std::io::Result<Vec<u8>> {
        Ok(self.0.clone())
    }
}

fn scratch() -> PathBuf {
    let base = std::env::var_os("DHRUVA_SCRATCH")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".cache/dhruva-scratch")
        });
    let dir = base
        .join("plugins")
        .join(format!("perf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// FNV-1a, as the guest does it, over `bytes`.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// Writes `len` bytes of a pattern that is not the same in every part, and
/// gives their checksum.
fn make_file(path: &std::path::Path, len: u64) -> u64 {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    let mut at = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    while at < len {
        let n = ((len - at) as usize).min(buf.len());
        for (i, b) in buf[..n].iter_mut().enumerate() {
            *b = ((at + i as u64).wrapping_mul(2_654_435_761) >> 13) as u8;
        }
        f.write_all(&buf[..n]).unwrap();
        sum = fnv(sum, &buf[..n]);
        at += n as u64;
    }
    f.flush().unwrap();
    sum
}

fn field(line: &str, key: &str) -> String {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("no {key} in {line:?}"))
        .to_string()
}

#[test]
#[ignore = "timing and 120 MB of disk: run with --release, see the header"]
fn a_20_mb_and_a_100_mb_file_are_read_in_parts_through_storage() {
    let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/plugins/storage-ops.wasm");
    let wasm = std::fs::read(&wasm_path).unwrap_or_else(|_| {
        panic!("build the test plugins first: scripts/build-plugins.sh ({wasm_path:?})")
    });
    let root = scratch();
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    PluginStore::open(&data)
        .unwrap()
        .upsert(&InstalledPlugin {
            id: ID.to_string(),
            version: "1.0.0".into(),
            sha256: [1; 32],
            key: None,
            source: InstallSource::File,
            on: true,
            granted: vec![],
            revoked: vec![],
            memory_bytes: 128 << 20,
            // 128 MiB: room for the 100 MB file and its 4 KiB.
            storage_bytes: 128 << 20,
            licence: "MIT".into(),
            host: HostKind::Gpl,
            notices_muted: false,
        })
        .unwrap();
    let folder = data.join("plugins").join(ID).join("data");
    std::fs::create_dir_all(&folder).unwrap();

    let t = Instant::now();
    let sum20 = make_file(&folder.join("big20.bin"), 20_000_000);
    let sum100 = make_file(&folder.join("big100.bin"), 100_000_000);
    println!("made the files in {} ms", t.elapsed().as_millis());

    let mut cfg = common::config(&root, &FakeClock::new());
    cfg.plugin_launcher = Some(Arc::new(dhruva_engine::plugins::InProcessLauncher::new()));
    cfg.plugin_hooks = PluginHooks {
        code: Some(Arc::new(WasmCode(wasm))),
        ..Default::default()
    };
    let e: Engine = common::open(cfg);
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = logs.clone();
    e.plugin_set_log_sink(Arc::new(move |l: &str| {
        sink.lock().unwrap().push(l.to_string())
    }));

    let end = Instant::now() + Duration::from_secs(600);
    let mut last = None::<Instant>;
    let mut started = Instant::now();
    let lines = loop {
        let state = e
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == ID)
            .map(|(_, s)| s);
        assert!(
            !matches!(state, Some(PluginState::Stopped { .. })),
            "the plugin stopped: {state:?} {:?}",
            logs.lock().unwrap()
        );
        let lines: Vec<String> = logs
            .lock()
            .unwrap()
            .iter()
            .filter_map(|l| l.split_once("script read-big ").map(|(_, r)| r.to_string()))
            .collect();
        if lines.len() >= 2 {
            break lines;
        }
        assert!(Instant::now() < end, "the job never ended: {lines:?}");
        // Sent again until it has begun: a start is dropped until the plugin runs.
        if lines.is_empty()
            && matches!(state, Some(PluginState::Running))
            && last.is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            e.plugin_test_start_job(ID, 1, "read-big");
            last = Some(Instant::now());
            started = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let wall = started.elapsed();

    println!("whole job (start to last line): {} ms", wall.as_millis());
    for (line, mb, want) in [(&lines[0], 20.0, sum20), (&lines[1], 100.0, sum100)] {
        assert!(
            line.starts_with(if mb < 50.0 { "big20.bin" } else { "big100.bin" }),
            "{line}"
        );
        let total: u64 = field(line, "total").parse().unwrap();
        assert_eq!(total as f64, mb * 1e6, "{line}");
        assert_eq!(field(line, "sum"), format!("{want:016x}"), "{line}");
        let read_us: f64 = field(line, "read_us").parse().unwrap();
        let total_us: f64 = field(line, "total_us").parse().unwrap();
        let waited_us: f64 = field(line, "waited_us").parse().unwrap();
        let waits = field(line, "waits");
        println!(
            "{mb:>5} MB: read calls {:>6.0} ms = {:>7.1} MB/s (with {waits} waits for the rate limit, {:.0} ms); \
             whole pass with waits and checksum {:>6.0} ms = {:>6.1} MB/s; checksum ok",
            read_us / 1e3,
            mb / (read_us / 1e6),
            waited_us / 1e3,
            total_us / 1e3,
            mb / (total_us / 1e6),
        );
    }
    // The plugin stayed up: its memory cap was never hit.
    assert!(
        e.plugin_states()
            .into_iter()
            .any(|(i, s)| i == ID && matches!(s, PluginState::Running)),
        "the plugin is not running at the end"
    );
    drop(e);
    let _ = std::fs::remove_dir_all(&root);
}
