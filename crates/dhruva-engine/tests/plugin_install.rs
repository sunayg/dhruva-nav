// SPDX-License-Identifier: GPL-3.0-or-later
//! Install, update, remove and the compile cache (plan Task 9), against a
//! fake host (and once against the real one with `range-rings`).
//!
//! Packages are built in Rust (`support/pkg.rs`); the same layout
//! `scripts/pack-plugin.sh` makes.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/pkg.rs"]
mod pkg;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::HostLauncher;
use dhruva_engine::plugins::package::{HostRule, ProjectKeys, Signature, Trust};
use dhruva_engine::plugins::{InProcessLauncher, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{Engine, HostKind, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(10);
const ID: &str = "org.example.rings";

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn scratch() -> TempDir {
    // TMPDIR points at the scratch folder when the tests run (never /tmp).
    TempDir::new().unwrap()
}

fn offers() -> Offers {
    Offers {
        layers: vec![LayerInfo {
            id: "ring".into(),
            name: "Ring".into(),
        }],
        panels: vec![],
        commands: vec![],
        settings_schema: None,
        wants: vec![],
    }
}

fn loaded(id: &str, compiled: Option<Vec<u8>>) -> FromHost {
    FromHost::Loaded {
        plugin: PluginId(id.into()),
        offers: offers(),
        compiled,
    }
}

fn is_load(m: &ToHost) -> bool {
    matches!(m, ToHost::Load { .. })
}

fn is_unload(m: &ToHost) -> bool {
    matches!(m, ToHost::Unload { .. })
}

struct Rig {
    dir: TempDir,
    time: PluginTime,
    launcher: FakeLauncher,
    hosts: Receiver<FakeHost>,
    engine: Engine,
}

impl Rig {
    fn new() -> Rig {
        Self::start(scratch())
    }

    fn start(dir: TempDir) -> Rig {
        Self::start_with(dir, None)
    }

    /// With a project key list instead of the shipped one (tests make their
    /// own keys; `None` uses the shipped ones).
    fn start_with(dir: TempDir, project_keys: Option<ProjectKeys>) -> Rig {
        let clock = FakeClock::new();
        let time = PluginTime::test();
        let (launcher, hosts) = FakeLauncher::new();
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
        cfg.plugin_hooks = PluginHooks {
            time: Some(time.clone()),
            code: None,
            project_keys,
            ..Default::default()
        };
        let engine = common::open(cfg);
        Rig {
            dir,
            time,
            launcher,
            hosts,
            engine,
        }
    }

    /// Close the engine and open a new one on the same folder.
    fn restart(self) -> Rig {
        let Rig { dir, engine, .. } = self;
        drop(engine);
        Self::start(dir)
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn folder(&self, id: &str) -> PathBuf {
        self.data().join("plugins").join(id)
    }

    fn host(&self) -> FakeHost {
        self.hosts.recv_timeout(WAIT).expect("a host was launched")
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    fn wait_state(&self, id: &str, want: PluginState) {
        wait_until(&format!("state of {id}"), || {
            self.state(id).as_ref() == Some(&want)
        });
    }

    /// Write a package file and return its path.
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let d = self.dir.path().join("pkgs");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    fn inspect(&self, name: &str, bytes: &[u8]) -> dhruva_engine::InstallOffer {
        let p = self.file(name, bytes);
        self.engine.plugin_inspect(&p).unwrap()
    }

    /// Inspect and install.
    fn install(&self, id: &str, version: &str, wasm: &[u8], extra: &str, turn_on: bool) {
        let b = pkg::package(id, version, wasm, extra, None);
        let o = self.inspect(&format!("{id}-{version}.dhruvaplugin"), &b);
        self.engine.plugin_install(o.token, turn_on, false).unwrap();
        self.engine.plugins_barrier();
    }

    /// A host that has loaded `ids`, answering with `compiled` each time.
    fn up(&self, ids: &[&str], compiled: Option<Vec<u8>>) -> FakeHost {
        let h = self.host();
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            h.send(&loaded(&plugin.0, compiled.clone()));
        }
        for id in ids {
            self.wait_state(id, PluginState::Running);
        }
        h
    }

    fn strikes(&self, id: &str) -> usize {
        PluginStore::open(&self.data()).unwrap().strikes(id).len()
    }
}

fn wasm_v(n: u32) -> Vec<u8> {
    pkg::component(&format!("version {n}"))
}

// ---------------------------------------------------------------- tests

#[test]
fn install_lays_out_the_folder_and_keeps_the_cache() {
    let r = Rig::new();
    let b = pkg::package(ID, "1.0.0", &wasm_v(1), "", None);
    let o = r.inspect("rings.dhruvaplugin", &b);
    assert_eq!(o.trust, Trust::New);
    assert_eq!(o.signature, Signature::Unsigned);
    assert_eq!(o.manifest.id, ID);
    r.engine.plugin_install(o.token, true, false).unwrap();
    let _h = r.up(&[ID], Some(vec![3; 64]));
    assert_eq!(r.engine.plugin_offered_layers(ID), vec!["ring".to_string()]);
    let f = r.folder(ID);
    assert!(f.join("package.dhruvaplugin").is_file());
    assert_eq!(std::fs::read(f.join("package.dhruvaplugin")).unwrap(), b);
    assert!(f.join("plugin.toml").is_file());
    assert!(f.join("data").is_dir());
    assert!(f.join("compiled.bin").is_file());
    // No half-written leftovers.
    for e in std::fs::read_dir(&f).unwrap() {
        let n = e.unwrap().file_name().to_string_lossy().to_string();
        assert!(!n.ends_with(".new") && !n.ends_with(".tmp"), "{n}");
    }
}

/// Pack `wasm` with the real `scripts/pack-plugin.sh`, as an author would.
fn pack_with_script(dir: &TempDir, wasm: &[u8]) -> PathBuf {
    pack_as(dir, ID, wasm)
}

fn pack_as(dir: &TempDir, id: &str, wasm: &[u8]) -> PathBuf {
    let src = dir.path().join(format!("src-{id}"));
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("plugin.wasm"), wasm).unwrap();
    std::fs::write(
        src.join("plugin.toml"),
        format!(
            "id = \"{id}\"\nname = \"Spin {id}\"\nversion = \"1.0.0\"\napi = \"0.2.0\"\n\
             author = \"A. Author\"\nlicence = \"MIT\"\n\
             source = \"https://example.org/p\"\ndescription = \"A test plugin.\"\n"
        ),
    )
    .unwrap();
    let p = dir.path().join(format!("{id}.dhruvaplugin"));
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/pack-plugin.sh");
    let out = std::process::Command::new("bash")
        .arg(&script)
        .arg(&src)
        .arg("-o")
        .arg(&p)
        .env("TMPDIR", dir.path())
        .output()
        .expect("bash runs");
    assert!(
        out.status.success(),
        "pack-plugin.sh failed (needs zip and sha256sum): {}",
        String::from_utf8_lossy(&out.stderr)
    );
    p
}

#[test]
fn install_then_running_offers_layer() {
    // The real host and the real sample plugin: its `init` reads the fix and
    // sets its layer and panel, and the engine answers while it loads.
    let wasm_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/plugins/range-rings.wasm");
    let wasm = std::fs::read(&wasm_path).unwrap_or_else(|_| {
        panic!("build the test plugins first: scripts/build-plugins.sh ({wasm_path:?})")
    });
    let dir = scratch();
    let clock = FakeClock::new();
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugin_launcher = Some(Arc::new(InProcessLauncher::new()));
    let engine = common::open(cfg);
    let p = pack_with_script(&dir, &wasm);
    let offer = engine.plugin_inspect(&p).unwrap();
    engine.plugin_install(offer.token, true, false).unwrap();
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        let ok = engine
            .plugin_states()
            .iter()
            .any(|(i, s)| i == ID && *s == PluginState::Running);
        if ok {
            break;
        }
        assert!(
            Instant::now() < end,
            "never ran: {:?}",
            engine.plugin_states()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(engine.plugin_offered_layers(ID), vec!["rings".to_string()]);
}

/// The real host compiles an installed component, the engine keeps the
/// result, and the next load uses it. (`range-rings` needs the engine to
/// answer its init requests, which come with the services of Tasks 10-13;
/// `spin-quick` asks for nothing.)
#[test]
fn install_compiles_with_the_real_host() {
    let wasm_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/plugins/spin-quick.wasm");
    let wasm = std::fs::read(&wasm_path).unwrap_or_else(|_| {
        panic!("build the test plugins first: scripts/build-plugins.sh ({wasm_path:?})")
    });
    let dir = scratch();
    let clock = FakeClock::new();
    let open = |dir: &TempDir| {
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(InProcessLauncher::new()));
        common::open(cfg)
    };
    let engine = open(&dir);
    let p = pack_with_script(&dir, &wasm);
    let offer = engine.plugin_inspect(&p).unwrap();
    engine.plugin_install(offer.token, true, false).unwrap();
    let running = |e: &Engine| {
        e.plugin_states()
            .iter()
            .any(|(i, s)| i == ID && *s == PluginState::Running)
    };
    let end = Instant::now() + Duration::from_secs(120);
    while !running(&engine) {
        assert!(
            Instant::now() < end,
            "never ran: {:?}",
            engine.plugin_states()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let bin = dir
        .path()
        .join("data/plugins")
        .join(ID)
        .join("compiled.bin");
    assert!(bin.is_file());
    let first = std::fs::read(&bin).unwrap();
    drop(engine);
    // Restart: loads from the cache, which stays as it is.
    let engine = open(&dir);
    let end = Instant::now() + Duration::from_secs(120);
    while !running(&engine) {
        assert!(Instant::now() < end, "never ran again");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(std::fs::read(&bin).unwrap(), first);
}

#[test]
fn install_off_stays_off_after_restart() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", false);
    r.engine.plugins_barrier();
    assert_eq!(r.state(ID), Some(PluginState::Off));
    assert_eq!(r.engine.plugins().len(), 1);
    let r = r.restart();
    assert_eq!(r.state(ID), Some(PluginState::Off));
    r.engine.plugins_barrier();
    // Nothing wants a host: none was started, and the plugin never loaded.
    assert_eq!(r.launcher.launches(), 0);
    // Turned on, it loads.
    r.engine.plugin_set_on(ID, true).unwrap();
    let h = r.up(&[ID], None);
    drop(h);
}

#[test]
fn update_keeps_settings_and_asks_only_new() {
    let r = Rig::new();
    let k = pkg::key(7);
    let v1 = pkg::package(ID, "1.0.0", &wasm_v(1), "", Some(&k));
    let o1 = r.inspect("v1.dhruvaplugin", &v1);
    assert_eq!(o1.trust, Trust::New);
    r.engine.plugin_install(o1.token, true, false).unwrap();
    let h = r.up(&[ID], None);
    r.engine
        .plugin_set_settings(ID, r#"{"ring_step_nm":2}"#)
        .unwrap();

    let extra =
        "[permissions]\nnetwork = \"Gets data\"\n[network]\nhosts = [\"api.example.org\"]\n";
    let v2 = pkg::package(ID, "2.0.0", &wasm_v(2), extra, Some(&k));
    let o2 = r.inspect("v2.dhruvaplugin", &v2);
    assert_eq!(o2.trust, Trust::SameKey);
    assert_eq!(o2.new_permissions, vec![Permission::Network]);
    assert_eq!(
        o2.new_hosts,
        vec![HostRule::Exact("api.example.org".into())]
    );
    assert!(!o2.position_and_network);
    r.engine.plugin_install(o2.token, true, false).unwrap();

    // v1 is unloaded before v2 loads.
    let Some(ToHost::Load {
        plugin,
        wasm,
        settings_json,
        permissions,
        ..
    }) = h.wait_for(
        WAIT,
        |m| matches!(m, ToHost::Load { wasm, .. } if *wasm == wasm_v(2)),
    )
    else {
        panic!("v2 never loaded")
    };
    assert_eq!(plugin.0, ID);
    assert_eq!(wasm, wasm_v(2));
    assert!(permissions.contains(&Permission::Network));
    let all = h.all();
    let unload = all.iter().position(is_unload).expect("v1 was unloaded");
    let load2 = all
        .iter()
        .rposition(|m| matches!(m, ToHost::Load { wasm, .. } if *wasm == wasm_v(2)))
        .unwrap();
    assert!(unload < load2, "unload comes before the new load");
    let v: serde_json::Value = serde_json::from_str(&settings_json).unwrap();
    assert_eq!(v["ring_step_nm"], 2);
    let st = PluginStore::open(&r.data()).unwrap();
    assert_eq!(st.get(ID).unwrap().unwrap().version, "2.0.0");
    assert!(st.settings(ID).unwrap().contains("ring_step_nm"));
}

// ---- updates ask again for anything that widens (plan Task 27)

const MIB: u64 = 1 << 20;

/// The manifest lines after the fixed ones: limits first (they are top-level
/// keys), then the network permission and hosts, if any.
fn limits_extra(memory_mib: u64, storage_mib: u64, hosts: &[&str]) -> String {
    let mut s = format!("memory_mib = {memory_mib}\nstorage_mib = {storage_mib}\n");
    if !hosts.is_empty() {
        let list: Vec<String> = hosts.iter().map(|h| format!("\"{h}\"")).collect();
        s += &format!(
            "[permissions]\nnetwork = \"Gets data\"\n[network]\nhosts = [{}]\n",
            list.join(", ")
        );
    }
    s
}

/// v1 installed (signed with key 7), then the offer for `v2_extra`.
fn update_offer(r: &Rig, v1_extra: &str, v2_extra: &str) -> dhruva_engine::InstallOffer {
    let k = pkg::key(7);
    let v1 = pkg::package(ID, "1.0.0", &wasm_v(1), v1_extra, Some(&k));
    let o1 = r.inspect("v1.dhruvaplugin", &v1);
    assert_eq!(o1.trust, Trust::New);
    assert!(!o1.widens(), "a new plugin is not a widening update");
    assert_eq!(o1.memory_raised_from_bytes, None);
    r.engine.plugin_install(o1.token, false, false).unwrap();
    let v2 = pkg::package(ID, "2.0.0", &wasm_v(2), v2_extra, Some(&k));
    let o2 = r.inspect("v2.dhruvaplugin", &v2);
    assert_eq!(o2.trust, Trust::SameKey);
    o2
}

fn row(r: &Rig) -> dhruva_engine::InstalledPlugin {
    PluginStore::open(&r.data())
        .unwrap()
        .get(ID)
        .unwrap()
        .unwrap()
}

#[test]
fn update_raising_memory_asks_again() {
    let r = Rig::new();
    let o = update_offer(&r, &limits_extra(64, 16, &[]), &limits_extra(256, 16, &[]));
    assert_eq!(o.memory_raised_from_bytes, Some(64 * MIB));
    assert_eq!(o.storage_raised_from_bytes, None);
    assert!(o.new_permissions.is_empty() && o.new_hosts.is_empty());
    assert!(o.widens(), "more memory is a widening");
    assert_eq!(o.manifest.memory_bytes, 256 * MIB);
    r.engine.plugin_install(o.token, false, false).unwrap();
    assert_eq!(row(&r).memory_bytes, 256 * MIB);
    assert_eq!(row(&r).version, "2.0.0");
}

#[test]
fn update_raising_storage_asks_again() {
    let r = Rig::new();
    let o = update_offer(&r, &limits_extra(64, 16, &[]), &limits_extra(64, 512, &[]));
    assert_eq!(o.storage_raised_from_bytes, Some(16 * MIB));
    assert_eq!(o.memory_raised_from_bytes, None);
    assert!(o.widens(), "more storage is a widening");
    r.engine.plugin_install(o.token, false, false).unwrap();
    assert_eq!(row(&r).storage_bytes, 512 * MIB);
}

/// Less, or the same, is not a widening: the update installs as before, and
/// the offer holds nothing new.
#[test]
fn update_with_no_widening_installs_without_asking() {
    let r = Rig::new();
    let o = update_offer(
        &r,
        &limits_extra(256, 128, &["api.example.org"]),
        &limits_extra(64, 16, &["api.example.org"]),
    );
    assert!(o.new_permissions.is_empty());
    assert!(o.new_hosts.is_empty());
    assert_eq!(o.memory_raised_from_bytes, None);
    assert_eq!(o.storage_raised_from_bytes, None);
    assert!(!o.widens());
    r.engine.plugin_install(o.token, false, false).unwrap();
    assert_eq!(row(&r).version, "2.0.0");
    assert_eq!(row(&r).memory_bytes, 64 * MIB);
    // The same limits again: also nothing new.
    let k = pkg::key(7);
    let v3 = pkg::package(
        ID,
        "3.0.0",
        &wasm_v(3),
        &limits_extra(64, 16, &["api.example.org"]),
        Some(&k),
    );
    let o3 = r.inspect("v3.dhruvaplugin", &v3);
    assert!(!o3.widens());
}

#[test]
fn update_with_a_new_permission_or_host_widens() {
    // A new host.
    let r = Rig::new();
    let o = update_offer(
        &r,
        &limits_extra(64, 16, &["a.example.org"]),
        &limits_extra(64, 16, &["a.example.org", "b.example.org"]),
    );
    assert_eq!(o.new_hosts, vec![HostRule::Exact("b.example.org".into())]);
    assert!(o.new_permissions.is_empty());
    assert!(o.widens());
    // A wider rule for the same name is new too.
    let r = Rig::new();
    let o = update_offer(
        &r,
        &limits_extra(64, 16, &["api.noaa.gov"]),
        &limits_extra(64, 16, &["*.noaa.gov"]),
    );
    assert_eq!(o.new_hosts, vec![HostRule::Wildcard("noaa.gov".into())]);
    assert!(o.widens());
    // A new permission.
    let r = Rig::new();
    let o = update_offer(
        &r,
        &limits_extra(64, 16, &[]),
        &format!(
            "{}[permissions]\nposition = \"Where you are\"\n",
            limits_extra(64, 16, &[])
        ),
    );
    assert_eq!(o.new_permissions, vec![Permission::Position]);
    assert!(o.widens());
}

/// An offer is a promise about what is new *against what is installed when it
/// was made*. If the installed plugin changes before Install, the person
/// has not seen what this update now adds: it is refused, and nothing is
/// installed.
#[test]
fn install_refuses_an_offer_whose_widening_changed_since() {
    let r = Rig::new();
    let k = pkg::key(7);
    let pack = |v: &str, n: u32, extra: &str| pkg::package(ID, v, &wasm_v(n), extra, Some(&k));
    let o1 = r.inspect(
        "v1.dhruvaplugin",
        &pack("1.0.0", 1, &limits_extra(256, 16, &[])),
    );
    r.engine.plugin_install(o1.token, false, false).unwrap();
    // 2.0.0 asks for the same 256 MiB: nothing new is shown.
    let o2 = r.inspect(
        "v2.dhruvaplugin",
        &pack("2.0.0", 2, &limits_extra(256, 16, &[])),
    );
    assert!(!o2.widens());
    // Meanwhile 1.5.0 (64 MiB) is installed.
    let o15 = r.inspect(
        "v15.dhruvaplugin",
        &pack("1.5.0", 3, &limits_extra(64, 16, &[])),
    );
    r.engine.plugin_install(o15.token, false, false).unwrap();
    // Now 2.0.0 would raise 64 to 256, which nobody was shown.
    assert!(r.engine.plugin_install(o2.token, false, false).is_err());
    assert_eq!(row(&r).version, "1.5.0");
    assert_eq!(row(&r).memory_bytes, 64 * MIB);
}

#[test]
fn different_key_update_needs_trust_flag() {
    let r = Rig::new();
    let (k1, k2) = (pkg::key(1), pkg::key(2));
    let v1 = pkg::package(ID, "1.0.0", &wasm_v(1), "", Some(&k1));
    let o = r.inspect("v1.dhruvaplugin", &v1);
    r.engine.plugin_install(o.token, false, false).unwrap();

    let v2 = pkg::package(ID, "2.0.0", &wasm_v(2), "", Some(&k2));
    let o = r.inspect("v2.dhruvaplugin", &v2);
    assert_eq!(o.trust, Trust::DifferentKey);
    assert!(r.engine.plugin_install(o.token, false, false).is_err());
    let st = PluginStore::open(&r.data()).unwrap();
    assert_eq!(st.get(ID).unwrap().unwrap().version, "1.0.0");
    assert_eq!(
        st.trusted_key(ID),
        Some(k1.verifying_key().to_bytes()),
        "the old key is still the trusted one"
    );
    // The refusal used the offer up or kept it: a fresh inspect works.
    let o = r.inspect("v2b.dhruvaplugin", &v2);
    r.engine.plugin_install(o.token, false, true).unwrap();
    let st = PluginStore::open(&r.data()).unwrap();
    assert_eq!(st.get(ID).unwrap().unwrap().version, "2.0.0");
    assert_eq!(st.trusted_key(ID), Some(k2.verifying_key().to_bytes()));
}

const KEPT: &str = "kept for Dhruva's own plugins";
const RESERVED: &str = "org.dhruva.harbours";

fn keys(k: &ed25519_dalek::SigningKey, revoked: bool) -> ProjectKeys {
    ProjectKeys::none().with_key(k.verifying_key().to_bytes(), revoked)
}

#[test]
fn reserved_id_installs_only_with_a_project_key() {
    let project = pkg::key(50);
    let r = Rig::start_with(scratch(), Some(keys(&project, false)));
    let id = RESERVED;
    // Unsigned and signed by another key: refused at inspect.
    for sk in [None, Some(pkg::key(51))] {
        let b = pkg::package(id, "1.0.0", &wasm_v(1), "", sk.as_ref());
        let p = r.file("r.dhruvaplugin", &b);
        let e = r.engine.plugin_inspect(&p).unwrap_err();
        assert!(e.to_string().contains(KEPT), "{e}");
    }
    assert!(
        PluginStore::open(&r.data())
            .unwrap()
            .get(id)
            .unwrap()
            .is_none()
    );
    // Signed by the project key: installs, and the key is the trusted one.
    let b = pkg::package(id, "1.0.0", &wasm_v(1), "", Some(&project));
    let o = r.inspect("ok.dhruvaplugin", &b);
    r.engine.plugin_install(o.token, false, false).unwrap();
    let st = PluginStore::open(&r.data()).unwrap();
    assert_eq!(st.get(id).unwrap().unwrap().version, "1.0.0");
    assert_eq!(st.trusted_key(id), Some(project.verifying_key().to_bytes()));
    drop(st);
    // An update with no signature, or another key, is refused too.
    for sk in [None, Some(pkg::key(51))] {
        let b = pkg::package(id, "2.0.0", &wasm_v(2), "", sk.as_ref());
        let p = r.file("u.dhruvaplugin", &b);
        let e = r.engine.plugin_inspect(&p).unwrap_err();
        assert!(e.to_string().contains(KEPT), "{e}");
    }
    let st = PluginStore::open(&r.data()).unwrap();
    assert_eq!(st.get(id).unwrap().unwrap().version, "1.0.0");
    drop(st);
    // A revoked project key: refused like any other signer, same text.
    let r2 = Rig::start_with(scratch(), Some(keys(&project, true)));
    let b = pkg::package(id, "1.0.0", &wasm_v(1), "", Some(&project));
    let p = r2.file("rev.dhruvaplugin", &b);
    let e = r2.engine.plugin_inspect(&p).unwrap_err();
    assert!(e.to_string().contains(KEPT), "{e}");
}

#[test]
fn project_key_rotation_is_the_same_author() {
    let (k1, k2) = (pkg::key(50), pkg::key(52));
    let both = ProjectKeys::none()
        .with_key(k1.verifying_key().to_bytes(), false)
        .with_key(k2.verifying_key().to_bytes(), false);
    let r = Rig::start_with(scratch(), Some(both));
    let v1 = pkg::package(RESERVED, "1.0.0", &wasm_v(1), "", Some(&k1));
    let o = r.inspect("v1.dhruvaplugin", &v1);
    r.engine.plugin_install(o.token, false, false).unwrap();
    let v2 = pkg::package(RESERVED, "2.0.0", &wasm_v(2), "", Some(&k2));
    let o = r.inspect("v2.dhruvaplugin", &v2);
    assert_eq!(o.trust, Trust::SameKey, "not 'a different author'");
    // No accept-new-key flag needed.
    r.engine.plugin_install(o.token, false, false).unwrap();
    let st = PluginStore::open(&r.data()).unwrap();
    assert_eq!(
        st.trusted_key(RESERVED),
        Some(k2.verifying_key().to_bytes())
    );
}

#[test]
fn plugin_signed_by_a_withdrawn_key_stops_at_start() {
    let project = pkg::key(50);
    let r = Rig::start_with(scratch(), Some(keys(&project, false)));
    // Installed and on, while the key is good.
    let b = pkg::package(RESERVED, "1.0.0", &wasm_v(1), "", Some(&project));
    let o = r.inspect("w.dhruvaplugin", &b);
    r.engine.plugin_install(o.token, true, false).unwrap();
    r.install(ID, "1.0.0", &wasm_v(9), "", true);
    let h = r.up(&[RESERVED, ID], None);
    drop(h);
    // The project withdraws the key; the engine starts again.
    let Rig { dir, engine, .. } = r;
    drop(engine);
    let r = Rig::start_with(dir, Some(keys(&project, true)));
    let h = r.host();
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    // Only the other plugin is loaded.
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    assert_eq!(plugin.0, ID);
    h.send(&loaded(&plugin.0, None));
    r.wait_state(ID, PluginState::Running);
    r.wait_state(
        RESERVED,
        PluginState::Stopped {
            reason: "This plugin's signature key was withdrawn. Reinstall it from its source."
                .into(),
        },
    );
    assert_eq!(r.strikes(RESERVED), 0);
    assert_eq!(r.strikes(ID), 0);
    // Turning it on again does not run it.
    let _ = r.engine.plugin_set_on(RESERVED, true);
    r.engine.plugins_barrier();
    assert!(matches!(
        r.state(RESERVED),
        Some(PluginState::Stopped { .. })
    ));
}

#[test]
fn downgrade_never_installs() {
    let r = Rig::new();
    r.install(ID, "2.0.0", &wasm_v(2), "", false);
    let b = pkg::package(ID, "1.0.0", &wasm_v(1), "", None);
    let o = r.inspect("old.dhruvaplugin", &b);
    assert_eq!(o.trust, Trust::Downgrade);
    assert!(r.engine.plugin_install(o.token, false, true).is_err());
    let st = PluginStore::open(&r.data()).unwrap();
    assert_eq!(st.get(ID).unwrap().unwrap().version, "2.0.0");
}

#[test]
fn remove_deletes_folder_and_keeps_key() {
    let r = Rig::new();
    let k = pkg::key(3);
    let b = pkg::package(ID, "1.0.0", &wasm_v(1), "", Some(&k));
    let o = r.inspect("a.dhruvaplugin", &b);
    r.engine.plugin_install(o.token, true, false).unwrap();
    let _h = r.up(&[ID], Some(vec![1, 2, 3]));
    r.engine
        .plugin_set_settings(ID, r#"{"ring_step_nm":2}"#)
        .unwrap();
    assert!(r.folder(ID).join("compiled.bin").is_file());

    r.engine.plugin_remove(ID).unwrap();
    r.engine.plugins_barrier();
    assert!(!r.folder(ID).exists());
    assert!(r.engine.plugins().is_empty());
    assert!(r.state(ID).is_none());
    let st = PluginStore::open(&r.data()).unwrap();
    assert!(st.get(ID).unwrap().is_none());
    assert!(st.settings(ID).is_none());
    assert_eq!(st.trusted_key(ID), Some(k.verifying_key().to_bytes()));
    assert!(matches!(
        r.engine.plugin_remove(ID),
        Err(dhruva_engine::EngineError::NotFound)
    ));
    // A reinstall by another key is still a different key.
    let b = pkg::package(ID, "1.0.0", &wasm_v(1), "", Some(&pkg::key(4)));
    let o = r.inspect("b.dhruvaplugin", &b);
    assert_eq!(o.trust, Trust::DifferentKey);
}

#[test]
fn tampered_compiled_cache_is_recompiled() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    let compiled = vec![9u8; 5000];
    let h = r.up(&[ID], Some(compiled.clone()));
    drop(h);
    let bin = r.folder(ID).join("compiled.bin");
    assert!(bin.is_file());

    // An honest restart hands the cache back.
    let r = r.restart();
    let h = r.host();
    let Some(ToHost::Load {
        compiled: c,
        first_run,
        ..
    }) = h.wait_for(WAIT, is_load)
    else {
        panic!("no load")
    };
    assert_eq!(c, Some(compiled.clone()));
    assert!(!first_run);
    drop(h);

    // Flip a byte, restart: the plugin recompiles and the file is rewritten.
    let r = {
        let bin = r.folder(ID).join("compiled.bin");
        let mut b = std::fs::read(&bin).unwrap();
        let n = b.len();
        b[n - 1] ^= 1;
        std::fs::write(&bin, &b).unwrap();
        r.restart()
    };
    let bin = r.folder(ID).join("compiled.bin");
    let tampered = std::fs::read(&bin).unwrap();
    let h = r.host();
    let Some(ToHost::Load {
        compiled: c,
        first_run,
        ..
    }) = h.wait_for(WAIT, is_load)
    else {
        panic!("no load")
    };
    assert_eq!(c, None, "the bad cache is not handed to the host");
    assert!(first_run);
    h.send(&loaded(ID, Some(compiled.clone())));
    r.wait_state(ID, PluginState::Running);
    assert_ne!(std::fs::read(&bin).unwrap(), tampered, "rewritten");
    assert_eq!(r.strikes(ID), 0, "a bad cache is nobody's fault");
    drop(h);
    // And the rewritten file is good.
    let r = r.restart();
    let h = r.host();
    let Some(ToHost::Load { compiled: c, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    assert_eq!(c, Some(compiled));
}

#[test]
fn truncated_or_empty_cache_is_a_miss_not_a_fault() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    drop(r.up(&[ID], Some(vec![5u8; 100])));
    let bin = r.folder(ID).join("compiled.bin");
    std::fs::write(&bin, b"").unwrap();
    let r = r.restart();
    let h = r.host();
    let Some(ToHost::Load { compiled, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    assert_eq!(compiled, None);
    assert_eq!(r.strikes(ID), 0);
}

#[test]
fn host_death_during_compile_discards_cache() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    drop(r.up(&[ID], Some(vec![7u8; 300])));
    let bin = r.folder(ID).join("compiled.bin");
    assert!(bin.is_file());

    let r = r.restart();
    let h = r.host();
    let Some(ToHost::Load { compiled, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    assert!(compiled.is_some());
    // The host dies while it loads (compiles) the plugin.
    h.die();
    wait_until("cache deleted", || !bin.exists());
    // An ordinary host death, by Task 7's rules: the one plugin that was
    // loading takes the strike.
    wait_until("strike", || r.strikes(ID) == 1);
    // After the back-off the next host gets no cache and compiles afresh.
    r.time.advance(Duration::from_secs(2));
    let h2 = r.host();
    let Some(ToHost::Load {
        compiled,
        first_run,
        ..
    }) = h2.wait_for(WAIT, is_load)
    else {
        panic!("no second load")
    };
    assert_eq!(compiled, None);
    assert!(first_run);
}

#[test]
fn compiled_bytes_the_host_dropped_mean_no_cache_but_a_working_plugin() {
    // A module over the 4 MiB message cap comes back as `compiled: None`.
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    drop(r.up(&[ID], None));
    assert_eq!(r.state(ID), Some(PluginState::Running));
    assert!(!r.folder(ID).join("compiled.bin").exists());
    assert!(r.folder(ID).join("plugin.wasm").is_file());
}

#[test]
fn cache_key_is_made_once_and_private() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    drop(r.up(&[ID], Some(vec![1; 10])));
    let key = r.data().join("plugins/cache.key");
    let meta = std::fs::metadata(&key).unwrap();
    assert_eq!(meta.len(), 32);
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    let first = std::fs::read(&key).unwrap();
    let r = r.restart();
    drop(r.up(&[ID], Some(vec![1; 10])));
    assert_eq!(std::fs::read(&key).unwrap(), first);
}

#[test]
fn clear_compiled_deletes_every_cache() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    r.install("org.example.two", "1.0.0", &wasm_v(5), "", true);
    drop(r.up(&[ID, "org.example.two"], Some(vec![1; 10])));
    let a = r.folder(ID).join("compiled.bin");
    let b = r.folder("org.example.two").join("compiled.bin");
    assert!(a.is_file() && b.is_file());
    r.engine.plugins_clear_compiled();
    assert!(!a.exists() && !b.exists());
}

#[test]
fn master_off_unloads_everything() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    r.install("org.example.two", "1.0.0", &wasm_v(5), "", true);
    let h = r.up(&[ID, "org.example.two"], None);
    assert!(r.engine.plugins_master_on() && r.engine.plugins_internet_on());
    r.engine.plugins_set_master(false);
    r.wait_state(ID, PluginState::Off);
    r.wait_state("org.example.two", PluginState::Off);
    assert!(!r.engine.plugins_master_on());
    wait_until("two unloads", || h.count(is_unload) == 2);
    // The plugins stay "on" in their records: the master is a separate switch.
    let st = PluginStore::open(&r.data()).unwrap();
    assert!(st.get(ID).unwrap().unwrap().on);
    assert!(!st.master_on());
    // Turning a plugin on does not get round the master switch.
    let loads = h.count(is_load);
    r.engine.plugin_set_on(ID, false).unwrap();
    r.engine.plugin_set_on(ID, true).unwrap();
    r.engine.plugin_turn_on("org.example.two").unwrap();
    r.engine.plugins_barrier();
    assert_eq!(r.state(ID), Some(PluginState::Off));
    assert_eq!(r.state("org.example.two"), Some(PluginState::Off));
    assert_eq!(h.count(is_load), loads);
    drop(h);

    // Still off after a restart: no host, no load.
    let r = r.restart();
    assert_eq!(r.state(ID), Some(PluginState::Off));
    r.engine.plugins_barrier();
    assert_eq!(r.launcher.launches(), 0);

    // Master back on: both load again.
    r.engine.plugins_set_master(true);
    let _h = r.up(&[ID, "org.example.two"], None);
}

#[test]
fn file_changed_since_inspect_is_refused() {
    let r = Rig::new();
    let b = pkg::package(ID, "1.0.0", &wasm_v(1), "", None);
    let p = r.file("a.dhruvaplugin", &b);
    let o = r.engine.plugin_inspect(&p).unwrap();
    // Another, equally valid package replaces the file.
    let b2 = pkg::package(ID, "1.0.0", &wasm_v(99), "", None);
    std::fs::write(&p, b2).unwrap();
    assert!(r.engine.plugin_install(o.token, true, false).is_err());
    let st = PluginStore::open(&r.data()).unwrap();
    assert!(st.get(ID).unwrap().is_none());
    assert!(!r.folder(ID).join("package.dhruvaplugin").exists());
    assert!(!r.folder(ID).join("plugin.wasm").exists());
    assert!(r.engine.plugins().is_empty());
}

#[test]
fn unplanted_bad_files_are_refused_at_inspect() {
    let r = Rig::new();
    assert!(
        r.engine
            .plugin_inspect(&r.dir.path().join("missing"))
            .is_err()
    );
    let p = r.file("junk.dhruvaplugin", b"not a zip at all, but long enough");
    assert!(r.engine.plugin_inspect(&p).is_err());
}

#[test]
fn offers_are_bounded_and_expire() {
    let r = Rig::new();
    let mut tokens = Vec::new();
    for i in 0..5u32 {
        let id = format!("org.example.p{i}");
        let b = pkg::package(&id, "1.0.0", &wasm_v(i), "", None);
        tokens.push(r.inspect(&format!("p{i}.dhruvaplugin"), &b).token);
    }
    let mut sorted = tokens.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 5, "tokens are distinct");
    // The fifth push dropped the oldest.
    assert!(r.engine.plugin_install(tokens[0], false, false).is_err());
    r.engine.plugin_install(tokens[1], false, false).unwrap();

    // The rest expire after ten minutes.
    r.time.advance(Duration::from_secs(601));
    assert!(r.engine.plugin_install(tokens[2], false, false).is_err());
    // An install uses its offer up.
    assert!(r.engine.plugin_install(tokens[1], false, false).is_err());
}

#[test]
fn crash_before_commit_leaves_the_old_plugin_working() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    drop(r.up(&[ID], None));
    let f = r.folder(ID);
    // A crash left the next version's files, but never wrote its record.
    std::fs::write(f.join("plugin.wasm.new"), wasm_v(2)).unwrap();
    std::fs::write(f.join("package.dhruvaplugin.new"), b"half").unwrap();
    let r = r.restart();
    let h = r.host();
    let Some(ToHost::Load { wasm, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    assert_eq!(wasm, wasm_v(1));
    assert!(!f.join("plugin.wasm.new").exists());
    assert!(!f.join("package.dhruvaplugin.new").exists());
}

#[test]
fn crash_after_commit_rolls_forward() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    drop(r.up(&[ID], None));
    let f = r.folder(ID);
    // The record of v2 was written; the files were not yet moved.
    std::fs::write(f.join("plugin.wasm.new"), wasm_v(2)).unwrap();
    let data = r.data();
    let Rig { dir, engine, .. } = r;
    drop(engine);
    {
        let st = PluginStore::open(&data).unwrap();
        let mut rec = st.get(ID).unwrap().unwrap();
        rec.version = "2.0.0".into();
        rec.sha256 = {
            use sha2::Digest;
            sha2::Sha256::digest(wasm_v(2)).into()
        };
        st.upsert(&rec).unwrap();
    }
    let r = Rig::start(dir);
    let h = r.host();
    let Some(ToHost::Load { wasm, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    assert_eq!(wasm, wasm_v(2));
    assert_eq!(std::fs::read(f.join("plugin.wasm")).unwrap(), wasm_v(2));
    assert!(!f.join("plugin.wasm.new").exists());
}

/// The offer and the installed row carry the icon name. An update that
/// changes it asks for nothing new.
#[test]
fn an_icon_is_passed_on_and_changing_it_asks_nothing() {
    let r = Rig::new();
    let extra = |icon: &str| format!("{icon}[permissions]\nposition = \"Draws rings\"\n");
    let o = update_offer(&r, &extra("icon = \"wind\"\n"), &extra("icon = \"fork\"\n"));
    assert_eq!(o.manifest.icon.as_deref(), Some("fork"));
    assert_eq!(r.engine.plugins()[0].icon.as_deref(), Some("wind"));
    assert!(!o.widens());
    assert!(o.new_permissions.is_empty() && o.new_hosts.is_empty());
    r.engine.plugin_install(o.token, false, false).unwrap();
    assert_eq!(r.engine.plugins()[0].icon.as_deref(), Some("fork"));

    // An update without one: no icon again.
    let k = pkg::key(7);
    let v3 = pkg::package(ID, "3.0.0", &wasm_v(3), &extra(""), Some(&k));
    let o3 = r.inspect("v3.dhruvaplugin", &v3);
    assert_eq!(o3.manifest.icon, None);
    assert!(!o3.widens());
    r.engine.plugin_install(o3.token, false, false).unwrap();
    assert_eq!(r.engine.plugins()[0].icon, None);
}

#[test]
fn plugins_lists_what_the_screen_needs() {
    let r = Rig::new();
    let k = pkg::key(8);
    let extra = "[permissions]\nposition = \"Draws rings\"\n";
    let b = pkg::package(ID, "1.0.0", &wasm_v(1), extra, Some(&k));
    let o = r.inspect("a.dhruvaplugin", &b);
    r.engine.plugin_install(o.token, false, false).unwrap();
    let list = r.engine.plugins();
    assert_eq!(list.len(), 1);
    let p = &list[0];
    assert_eq!(p.id, ID);
    assert_eq!(p.name, "Range rings");
    assert_eq!(p.version, "1.0.0");
    assert_eq!(p.author, "A. Author");
    assert_eq!(p.licence, "MIT");
    assert!(p.signed);
    let fp = p.key_fingerprint.clone().unwrap();
    let groups: Vec<&str> = fp.split(' ').collect();
    assert_eq!(groups.len(), 8);
    assert!(groups.iter().all(|g| g.len() == 4));
    assert_eq!(p.state, PluginState::Off);
    assert_eq!(
        p.permissions,
        vec![(Permission::Position, "Draws rings".to_string(), true)]
    );
    assert!(!p.built_in);

    r.engine
        .plugin_revoke(ID, Permission::Position, true)
        .unwrap();
    assert!(!r.engine.plugins()[0].permissions[0].2);
    assert!(
        r.engine
            .plugin_revoke(ID, Permission::Network, true)
            .is_err(),
        "not granted"
    );
}

#[test]
fn new_permissions_shown_and_grantable() {
    let r = Rig::new();
    let k = pkg::key(8);
    let extra = "[permissions]\nfields_read = \"Reads wind from other plugins\"\nchart_query = \"Checks routes for land\"\n";
    let b = pkg::package(ID, "1.0.0", &wasm_v(1), extra, Some(&k));
    let o = r.inspect("a.dhruvaplugin", &b);
    // The install screen gets both, with the reasons the plugin gave.
    let shown: Vec<_> = o
        .manifest
        .permissions
        .iter()
        .map(|(p, why)| (*p, why.as_str()))
        .collect();
    assert!(shown.contains(&(Permission::FieldsRead, "Reads wind from other plugins")));
    assert!(shown.contains(&(Permission::ChartQuery, "Checks routes for land")));
    r.engine.plugin_install(o.token, false, false).unwrap();
    let granted = |r: &Rig, p: Permission| {
        r.engine.plugins()[0]
            .permissions
            .iter()
            .find(|(q, _, _)| *q == p)
            .map(|(_, _, on)| *on)
    };
    assert_eq!(granted(&r, Permission::FieldsRead), Some(true));
    assert_eq!(granted(&r, Permission::ChartQuery), Some(true));
    // Revoke and grant again, like any other.
    r.engine
        .plugin_revoke(ID, Permission::ChartQuery, true)
        .unwrap();
    assert_eq!(granted(&r, Permission::ChartQuery), Some(false));
    r.engine
        .plugin_revoke(ID, Permission::ChartQuery, false)
        .unwrap();
    assert_eq!(granted(&r, Permission::ChartQuery), Some(true));
    // An update that adds one asks again for that one only.
    let extra2 = format!("{extra}position = \"Where you are\"\n");
    let b2 = pkg::package(ID, "1.1.0", &wasm_v(1), &extra2, Some(&k));
    let o2 = r.inspect("b.dhruvaplugin", &b2);
    assert_eq!(o2.new_permissions, vec![Permission::Position]);
}

#[test]
fn update_while_loading_waits_for_the_old_answer_and_keeps_its_cache_out() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    let h = r.host();
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .unwrap();
    // v1 is loading (compiling) and has not answered.
    assert!(h.wait_for(WAIT, is_load).is_some());
    r.install(ID, "2.0.0", &wasm_v(2), "", true);
    r.engine.plugins_barrier();
    assert_eq!(h.count(is_load), 1, "v2 waits for v1's answer");
    h.send(&loaded(ID, Some(vec![1; 50])));
    let Some(ToHost::Load { wasm, .. }) = h.wait_for(
        WAIT,
        |m| matches!(m, ToHost::Load { wasm, .. } if *wasm == wasm_v(2)),
    ) else {
        panic!("v2 never loaded")
    };
    assert_eq!(wasm, wasm_v(2));
    assert!(
        !r.folder(ID).join("compiled.bin").exists(),
        "v1's compiled code is not v2's cache"
    );
    h.send(&loaded(ID, Some(vec![2; 50])));
    r.wait_state(ID, PluginState::Running);
    assert!(r.folder(ID).join("compiled.bin").is_file());
}

#[test]
fn update_while_loading_with_turn_on_false_does_not_load_the_new_version() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    let h = r.host();
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .unwrap();
    assert!(h.wait_for(WAIT, is_load).is_some());
    // The update is installed switched off while v1 is still loading.
    r.install(ID, "2.0.0", &wasm_v(2), "", false);
    h.send(&loaded(ID, None));
    r.wait_state(ID, PluginState::Off);
    r.engine.plugins_barrier();
    assert_eq!(h.count(is_load), 1, "v2 never loads");
    assert!(h.count(is_unload) >= 1, "v1 is unloaded");
}

#[test]
fn a_load_during_an_install_does_not_wipe_its_files() {
    // A host restart (any load of the plugin) while an update is being
    // written must leave the update's `.new` files alone.
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    drop(r.up(&[ID], None));
    let f = r.folder(ID);
    std::fs::write(f.join("package.dhruvaplugin.new"), b"being written").unwrap();
    // The host dies and comes back: the plugin loads again.
    r.launcher.kill(HostKind::Gpl);
    wait_until("the death was seen", || r.launcher.exits() >= 1);
    r.engine.plugins_barrier();
    r.time.advance(Duration::from_secs(2));
    let h = r.host();
    assert!(h.wait_for(WAIT, is_load).is_some());
    assert_eq!(
        std::fs::read(f.join("package.dhruvaplugin.new")).unwrap(),
        b"being written"
    );
}

#[test]
fn removing_a_busy_plugin_does_not_kill_the_host() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    r.install("org.example.two", "1.0.0", &wasm_v(5), "", true);
    let h = r.up(&[ID, "org.example.two"], None);
    r.engine.plugin_remove(ID).unwrap();
    r.engine.plugins_barrier();
    // Messages the host sent before it saw the Unload arrive late.
    let late = |req| FromHost::Request {
        plugin: PluginId(ID.into()),
        req: ReqId(req),
        request: Request::ReadFix,
    };
    h.send(&late(1));
    h.send(&FromHost::Fault {
        plugin: PluginId(ID.into()),
        kind: FaultKind::Trap,
        text: "late".into(),
    });
    r.engine.plugins_barrier();
    h.send(&late(2));
    r.engine.plugins_barrier();
    assert_eq!(r.launcher.kills(), 0, "the shared host lives");
    assert_eq!(r.state("org.example.two"), Some(PluginState::Running));
    assert_eq!(r.strikes("org.example.two"), 0);
}

#[test]
fn an_update_to_the_other_host_drops_the_old_hosts_late_messages() {
    let r = Rig::new();
    r.install(ID, "1.0.0", &wasm_v(1), "", true);
    let h = r.up(&[ID], None);
    let v2 = pkg::package_licensed(ID, "2.0.0", &wasm_v(2), "", None, "LicenseRef-Proprietary");
    let o = r.inspect("v2.dhruvaplugin", &v2);
    r.engine.plugin_install(o.token, true, false).unwrap();
    r.engine.plugins_barrier();
    // v2 loads on the other host.
    let h2 = r.host();
    h2.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .unwrap();
    assert!(h2.wait_for(WAIT, is_load).is_some());
    // v1's host says something about v1 after the move.
    h.send(&FromHost::Request {
        plugin: PluginId(ID.into()),
        req: ReqId(1),
        request: Request::ReadFix,
    });
    r.engine.plugins_barrier();
    assert_eq!(r.launcher.kills(), 0);
    h2.send(&loaded(ID, None));
    r.wait_state(ID, PluginState::Running);
}

/// A plugin whose offers are 5 MiB cannot be reported in one message. Its
/// load fails with a plain reason, and the shared host and the plugins
/// beside it are untouched.
#[test]
fn a_plugin_with_huge_offers_fails_its_own_load_only() {
    let plugin = |n: &str| {
        let p =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/plugins/{n}.wasm"));
        std::fs::read(&p).unwrap_or_else(|_| panic!("build the test plugins first ({p:?})"))
    };
    let dir = scratch();
    let clock = FakeClock::new();
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugin_launcher = Some(Arc::new(InProcessLauncher::new()));
    let engine = common::open(cfg);
    for (id, w) in [
        ("org.example.spin", plugin("spin-quick")),
        ("org.example.big", plugin("big-offers")),
    ] {
        let p = pack_as(&dir, id, &w);
        let o = engine.plugin_inspect(&p).unwrap();
        engine.plugin_install(o.token, true, false).unwrap();
    }
    let state = |id: &str| {
        engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    };
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        let big = matches!(state("org.example.big"), Some(PluginState::Stopped { .. }));
        let spin = state("org.example.spin") == Some(PluginState::Running);
        if big && spin {
            break;
        }
        assert!(
            Instant::now() < end,
            "big: {:?}, spin: {:?}",
            state("org.example.big"),
            state("org.example.spin")
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // It stays so: the host was not killed and nothing restarted.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(state("org.example.spin"), Some(PluginState::Running));
    let st = PluginStore::open(&dir.path().join("data")).unwrap();
    assert_eq!(st.strikes("org.example.spin").len(), 0);
}

/// A plugin built for an older interface version cannot link. The real host
/// refuses it with words a person can act on; the engine shows them as the
/// reason it is stopped. It is not a crash: no strike, no restart, and the
/// plugin beside it runs on.
#[test]
fn plugin_built_for_older_interface_says_rebuild_not_strike() {
    let plugin = |n: &str| {
        let p =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/plugins/{n}.wasm"));
        std::fs::read(&p).unwrap_or_else(|_| panic!("build the test plugins first ({p:?})"))
    };
    let dir = scratch();
    let clock = FakeClock::new();
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugin_launcher = Some(Arc::new(InProcessLauncher::new()));
    let engine = common::open(cfg);
    for (id, w) in [
        ("org.example.spin", plugin("spin-quick")),
        ("org.example.old", plugin("old-interface")),
    ] {
        let p = pack_as(&dir, id, &w);
        let o = engine.plugin_inspect(&p).unwrap();
        engine.plugin_install(o.token, true, false).unwrap();
    }
    let state = |id: &str| {
        engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    };
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        let old = matches!(state("org.example.old"), Some(PluginState::Stopped { .. }));
        let spin = state("org.example.spin") == Some(PluginState::Running);
        if old && spin {
            break;
        }
        assert!(
            Instant::now() < end,
            "old: {:?}, spin: {:?}",
            state("org.example.old"),
            state("org.example.spin")
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        state("org.example.old"),
        Some(PluginState::Stopped {
            reason: "Rebuild this plugin for this Dhruva".into()
        })
    );
    // It stays so: nothing restarted, nobody struck.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(state("org.example.spin"), Some(PluginState::Running));
    let st = PluginStore::open(&dir.path().join("data")).unwrap();
    assert_eq!(st.strikes("org.example.old").len(), 0);
    assert_eq!(st.strikes("org.example.spin").len(), 0);
}

#[test]
fn offer_shows_the_same_key_fingerprint_as_the_installed_row() {
    let r = Rig::new();
    let k = pkg::key(9);
    let signed = pkg::package(ID, "1.0.0", &wasm_v(1), "", Some(&k));
    let o = r.inspect("signed.dhruvaplugin", &signed);
    let fp = o.key_fingerprint().expect("a signed offer has one");
    assert_eq!(fp.split(' ').count(), 8);
    assert!(fp.split(' ').all(|g| g.len() == 4));
    r.engine.plugin_install(o.token, false, false).unwrap();
    assert_eq!(r.engine.plugins()[0].key_fingerprint, Some(fp));

    let r = Rig::new();
    let unsigned = pkg::package(ID, "1.0.0", &wasm_v(1), "", None);
    let o = r.inspect("unsigned.dhruvaplugin", &unsigned);
    assert_eq!(o.key_fingerprint(), None);
}

#[test]
fn switches_read_off_when_there_is_no_plugin_store() {
    // Plugins disabled: no store to read. Neither switch claims "on": a
    // screen that shows it must not suggest plugins or the internet work.
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock::new();
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugins_disabled = true;
    let e = common::open(cfg);
    assert!(!e.plugins_master_on());
    assert!(!e.plugins_internet_on());
}

/// A package signed with the project's real key installs under a reserved
/// id, using only the keys the app ships. Signing needs the maintainer's
/// secret key, so this runs only when `DHRUVA_SIGNED_PLUGIN` names a
/// package made with `scripts/pack-plugin.sh -k` and an `org.dhruva.*` id.
#[test]
#[ignore = "needs DHRUVA_SIGNED_PLUGIN, a package signed with the project key"]
fn package_signed_with_project_key_installs() {
    let Some(path) = std::env::var_os("DHRUVA_SIGNED_PLUGIN") else {
        panic!("set DHRUVA_SIGNED_PLUGIN to a signed .dhruvaplugin");
    };
    let r = Rig::start_with(scratch(), None);
    let o = r.engine.plugin_inspect(Path::new(&path)).unwrap();
    let id = o.manifest.id.clone();
    assert!(id.starts_with("org.dhruva."), "{id} is not a reserved id");
    let Signature::Signed { key } = o.signature else {
        panic!("the package is not signed")
    };
    assert!(
        ProjectKeys::shipped().is_active(&key),
        "not the project key"
    );
    r.engine.plugin_install(o.token, false, false).unwrap();
    r.engine.plugins_barrier();
    assert_eq!(r.state(&id), Some(PluginState::Off));
    assert!(r.folder(&id).join("package.dhruvaplugin").is_file());
}

/// A package with this id and name.
fn named(id: &str, name: &str, version: &str) -> Vec<u8> {
    let wasm = pkg::component("named");
    pkg::package_named(id, name, version, &wasm, "", None, "MIT")
}

#[test]
fn a_name_in_use_by_another_plugin_is_refused() {
    let r = Rig::start(scratch());
    let o = r.inspect(
        "a.dhruvaplugin",
        &named("org.example.a", "Harbours", "1.0.0"),
    );
    r.engine.plugin_install(o.token, false, false).unwrap();
    let other = r.file(
        "b.dhruvaplugin",
        &named("org.example.b", "  HARBOURS ", "1.0.0"),
    );
    let e = r.engine.plugin_inspect(&other).unwrap_err();
    assert!(
        e.to_string()
            .contains("You already have a plugin called Harbours."),
        "{e}"
    );
    // An update of the same plugin keeps its name.
    let o = r.inspect(
        "a2.dhruvaplugin",
        &named("org.example.a", "Harbours", "1.1.0"),
    );
    r.engine.plugin_install(o.token, false, false).unwrap();
    // Once it is gone the name is free.
    r.engine.plugin_remove("org.example.a").unwrap();
    r.engine.plugin_inspect(&other).unwrap();
}

#[test]
fn weather_is_a_free_name_with_none_installed() {
    let r = Rig::start(scratch());
    for (id, name) in [
        ("org.example.w", "Weather"),
        ("org.example.r", "Routing"),
        ("org.example.wr", "Weather routing"),
    ] {
        let o = r.inspect(&format!("{id}.dhruvaplugin"), &named(id, name, "1.0.0"));
        r.engine.plugin_install(o.token, false, false).unwrap();
    }
}

/// What an update of the app can leave behind: a plugin installed for an API
/// it no longer has. Only that one stops, its Menu row says why by its name,
/// and nothing of it is thrown away.
#[test]
fn a_plugin_that_no_longer_fits_stops_alone() {
    let r = Rig::start(scratch());
    for id in ["org.example.old", "org.example.other"] {
        r.install(id, "1.0.0", &pkg::component("fit"), "", true);
    }
    let manifest = r.folder("org.example.old").join("plugin.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replace("api = \"0.2.0\"", "api = \"0.1.0\""),
    )
    .unwrap();
    r.engine
        .plugin_set_settings("org.example.old", "{\"a\":1}")
        .unwrap();

    let r = r.restart();
    let _host = r.up(&["org.example.other"], None);
    wait_until("the old one stopped", || {
        matches!(
            r.state("org.example.old"),
            Some(PluginState::Stopped { .. })
        )
    });
    let row = r.engine.plugin_stopped_panels();
    assert_eq!(row.len(), 1, "{row:?}");
    assert_eq!(row[0].plugin, "org.example.old");
    assert_eq!(
        row[0].state,
        PluginState::Stopped {
            reason: "Range rings old needs an update to work with this version of Dhruva.".into()
        }
    );
    assert!(r.folder("org.example.old").join("plugin.toml").exists());
    assert_eq!(
        r.engine.plugin_settings("org.example.old").unwrap(),
        "{\"a\":1}"
    );
    let store = PluginStore::open(&r.data()).unwrap();
    assert_eq!(store.strikes("org.example.old").len(), 0);
}
