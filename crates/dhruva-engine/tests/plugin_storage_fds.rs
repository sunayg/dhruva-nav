// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine holds every file a plugin opened (spec §10.3). When the host
//! dies, none of them stays open. This is its own test file because it counts
//! the process's open files: no other test may open or close any meanwhile.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::{PluginCode, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{EngineEvent, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::FakeLauncher;
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(60);
const A: &str = "org.a";

struct FakeCode;

impl PluginCode for FakeCode {
    fn wasm(&self, id: &str) -> std::io::Result<Vec<u8>> {
        Ok(format!("wasm:{id}").into_bytes())
    }
}

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd").unwrap().count()
}

/// Every open file of this process that is `target` or lies under it.
fn open_under(targets: &[&std::path::Path]) -> Vec<std::path::PathBuf> {
    std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .flatten()
        .filter_map(|e| std::fs::read_link(e.path()).ok())
        .filter(|l| targets.iter().any(|t| l.starts_with(t)))
        .collect()
}

#[test]
fn a_host_that_dies_mid_transfer_leaves_no_file_open_in_the_engine() {
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    PluginStore::open(&data)
        .unwrap()
        .upsert(&InstalledPlugin {
            id: A.into(),
            version: "1.0.0".into(),
            sha256: [1; 32],
            key: None,
            source: InstallSource::File,
            on: true,
            granted: vec![Permission::Files],
            revoked: vec![],
            memory_bytes: 128 << 20,
            storage_bytes: 64 << 20,
            licence: "MIT".into(),
            host: HostKind::Gpl,
            notices_muted: false,
        })
        .unwrap();
    let clock = FakeClock::new();
    let time = PluginTime::test();
    let (launcher, hosts) = FakeLauncher::new();
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
    cfg.plugin_hooks = PluginHooks {
        time: Some(time),
        code: Some(Arc::new(FakeCode)),
        ..Default::default()
    };
    let engine = common::open(cfg);
    let rx = engine.subscribe();
    let h = hosts.recv_timeout(WAIT).unwrap();
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, |m| matches!(m, ToHost::Load { .. }))
    else {
        panic!("no load")
    };
    h.send(&FromHost::Loaded {
        plugin,
        offers: Offers {
            layers: vec![],
            panels: vec![],
            commands: vec![],
            settings_schema: None,
            wants: vec![],
        },
        compiled: None,
        tools: Vec::new(),
    });
    wait_until("running", || {
        engine
            .plugin_states()
            .iter()
            .any(|(i, s)| i == A && *s == PluginState::Running)
    });
    wait_until("idle", || engine.plugin_file_pool_idle());
    let base = open_fds();

    // A storage write, so the count has something to equal.
    h.send(&FromHost::Request {
        plugin: PluginId(A.into()),
        req: ReqId(900),
        request: Request::Storage(StorageOp::Write {
            name: "kept.bin".into(),
            offset: 0,
            data: vec![3u8; 10_000],
        }),
    });
    h.wait_for(
        WAIT,
        |m| matches!(m, ToHost::Reply { req, .. } if req.0 == 900),
    )
    .expect("written");

    // Three picked files, open in the engine, and a storage read on its way.
    let f = dir.path().join("pick.bin");
    std::fs::write(&f, vec![9u8; 3 << 20]).unwrap();
    for n in 1..=3u64 {
        h.send(&FromHost::Request {
            plugin: PluginId(A.into()),
            req: ReqId(n),
            request: Request::PickFile {
                title: "t".into(),
                extensions: vec![],
            },
        });
        let end = Instant::now() + WAIT;
        let req = loop {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(EngineEvent::Plugins(dhruva_engine::plugins::PluginEvent::PickFile {
                    req,
                    ..
                })) => break req,
                Ok(_) => {}
                Err(_) => panic!("the app was never asked"),
            }
        };
        engine.plugin_file_picked(req, Some(f.clone()));
        h.wait_for(
            WAIT,
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
        )
        .expect("picked");
    }
    // The engine publishes the count after its own pass, so it can lag the
    // reply on a loaded machine.
    wait_until("three picked files are open", || {
        engine.plugin_picked_open(A) == 3
    });
    assert!(open_fds() >= base + 3, "the engine holds the files now");
    // What must be gone when the host dies: the picked file, and anything
    // under the plugin's data folder (the folder itself is held open too).
    // The paths are the real ones, as /proc shows them.
    let picked = f.canonicalize().unwrap();
    let folder = dir
        .path()
        .join("data/plugins")
        .join(A)
        .join("data")
        .canonicalize()
        .unwrap();
    let watched = [picked.as_path(), folder.as_path()];
    // The check can see them while they are open (else it proves nothing).
    let held = open_under(&watched);
    assert!(
        held.contains(&picked) && held.contains(&folder),
        "the check sees the open files: {held:?}"
    );
    for n in 10..14u64 {
        h.send(&FromHost::Request {
            plugin: PluginId(A.into()),
            req: ReqId(n),
            request: Request::PickedRead {
                pick: 1,
                offset: 0,
                len: u32::MAX,
            },
        });
    }

    // The host dies in the middle of it.
    h.die();
    wait_until("the plugin is no longer running", || {
        engine
            .plugin_states()
            .iter()
            .any(|(i, s)| i == A && *s != PluginState::Running)
    });
    wait_until("no picked file is kept", || {
        engine.plugin_picked_open(A) == 0
    });
    wait_until("the file workers are idle", || {
        engine.plugin_file_pool_idle()
    });
    // Not one link left to the picked file or to anything in the plugin's
    // folder (the count below could hide a leak behind a file closed
    // elsewhere).
    wait_until(
        "no open file is the picked one or in the plugin's folder",
        || open_under(&watched).is_empty(),
    );
    wait_until("the engine's open files are back", || open_fds() <= base);
    // The quota count is what the disk holds.
    let folder = dir.path().join("data/plugins").join(A).join("data");
    let on_disk = dhruva_engine::plugins::services::scan_folder(&folder, 1000, 8).bytes;
    assert_eq!(on_disk, 10_000 + 4096);
    assert_eq!(engine.plugin_quota_stored(A), Some(on_disk));
}
