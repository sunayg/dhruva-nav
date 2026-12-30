// SPDX-License-Identifier: GPL-3.0-or-later
//! The network broker, picked files and jobs (plan Task 13, spec §10.2,
//! §10.3). A fake host plays the plugin host. The server is local HTTPS on
//! 127.0.0.1 with a certificate made at test time; names are mapped to it by
//! a test resolver, and the one address 127.0.0.1 is let through by the test
//! settings only. Nothing here reaches a real network, and nothing waits on
//! the clock: the server and the test hand each other turns by channel.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/net_server.rs"]
mod net_server;

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::net::{NetTest, Resolver, address_allowed, is_device_address};
use dhruva_engine::plugins::{
    PluginCode, PluginEvent, PluginHooks, PluginState, PluginTime, StorageHook,
};
use dhruva_engine::{Engine, EngineEvent, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use net_server::{Handler, Server, respond, respond_head_open};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(20);
const A: &str = "org.example.a";
const B: &str = "org.example.b";
const HOST: &str = "tiles.example.org";
const NET: &[Permission] = &[Permission::Network];

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::yield_now();
    }
}

struct FakeCode;

impl PluginCode for FakeCode {
    fn wasm(&self, id: &str) -> std::io::Result<Vec<u8>> {
        Ok(format!("wasm:{id}").into_bytes())
    }
}

/// Names to addresses, as the test says. A name not listed goes to
/// 127.0.0.1. `then` gives the answers one at a time (the last one stays).
#[derive(Default)]
struct MapResolver {
    map: Mutex<HashMap<String, Vec<IpAddr>>>,
    then: Mutex<VecDeque<Vec<IpAddr>>>,
    calls: AtomicUsize,
}

impl MapResolver {
    fn set(&self, host: &str, ips: &[&str]) {
        self.map.lock().unwrap().insert(
            host.into(),
            ips.iter().map(|s| s.parse().unwrap()).collect(),
        );
    }
}

impl Resolver for MapResolver {
    fn resolve(&self, host: &str, _port: u16) -> std::io::Result<Vec<IpAddr>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        {
            let mut q = self.then.lock().unwrap();
            if q.len() > 1 {
                return Ok(q.pop_front().unwrap());
            } else if let Some(last) = q.front() {
                return Ok(last.clone());
            }
        }
        Ok(self
            .map
            .lock()
            .unwrap()
            .get(host)
            .cloned()
            .unwrap_or_else(|| vec!["127.0.0.1".parse().unwrap()]))
    }
}

struct Spec {
    id: &'static str,
    perms: &'static [Permission],
    hosts: Vec<&'static str>,
    storage_bytes: u64,
    /// Top-level lines added to its kept `plugin.toml`.
    extra: &'static str,
}

fn spec(id: &'static str) -> Spec {
    Spec {
        id,
        perms: NET,
        hosts: vec![HOST],
        storage_bytes: 64 << 20,
        extra: "",
    }
}

fn installed(s: &Spec) -> InstalledPlugin {
    InstalledPlugin {
        id: s.id.to_string(),
        version: "1.0.0".into(),
        sha256: [1; 32],
        key: None,
        source: InstallSource::File,
        on: true,
        granted: s.perms.to_vec(),
        revoked: vec![],
        memory_bytes: 128 << 20,
        storage_bytes: s.storage_bytes,
        licence: "MIT".into(),
        host: HostKind::Gpl,
        notices_muted: false,
    }
}

fn manifest(s: &Spec) -> String {
    let q = |v: &[&str]| {
        v.iter()
            .map(|h| format!("\"{h}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut m = format!(
        "id = \"{}\"\nname = \"Net test\"\nversion = \"1.0.0\"\napi = \"0.2.0\"\nauthor = \"A\"\n\
         licence = \"MIT\"\nsource = \"https://example.org/p\"\ndescription = \"A test.\"\n{}[permissions]\n",
        s.id, s.extra
    );
    for p in s.perms {
        let n = match p {
            Permission::Network => "network",
            Permission::Files => "files",
            _ => continue,
        };
        m.push_str(&format!("{n} = \"A reason\"\n"));
    }
    if s.perms.contains(&Permission::Network) {
        m.push_str(&format!("[network]\nhosts = [{}]\n", q(&s.hosts)));
    }
    m.push_str("[files]\n\"plugin.wasm\" = \"");
    m.push_str(&"00".repeat(32));
    m.push_str("\"\n");
    m
}

fn offers(panels: &[&str]) -> Offers {
    Offers {
        layers: vec![],
        panels: panels
            .iter()
            .map(|p| PanelInfo {
                id: p.to_string(),
                title: p.to_string(),
                menu: true,
            })
            .collect(),
        commands: vec![],
        settings_schema: None,
        wants: vec![],
    }
}

struct Rig {
    dir: TempDir,
    hosts: Receiver<FakeHost>,
    engine: Engine,
    resolver: Arc<MapResolver>,
    next_req: Mutex<u64>,
}

impl Rig {
    fn new(specs: &[Spec], cert: &[u8], allow_loopback: bool) -> Rig {
        Rig::build(specs, cert, allow_loopback, |_| {})
    }

    /// Like `new`, with a change to the broker's test settings.
    fn build(
        specs: &[Spec],
        cert: &[u8],
        allow_loopback: bool,
        tweak: impl FnOnce(&mut NetTest),
    ) -> Rig {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        {
            let store = PluginStore::open(&data).unwrap();
            for s in specs {
                store.upsert(&installed(s)).unwrap();
                let folder = data.join("plugins").join(s.id);
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(folder.join("plugin.toml"), manifest(s)).unwrap();
            }
        }
        let clock = FakeClock::new();
        let (launcher, hosts) = FakeLauncher::new();
        let resolver = Arc::new(MapResolver::default());
        let mut net = NetTest {
            resolver: Some(resolver.clone()),
            allow: if allow_loopback {
                vec!["127.0.0.1".parse().unwrap()]
            } else {
                vec![]
            },
            roots: if cert.is_empty() {
                vec![]
            } else {
                vec![cert.to_vec()]
            },
            // The test server's port is random, and the machine's own
            // addresses (127.0.0.1 among them) are not the point here.
            any_port: true,
            interfaces: Some(vec![]),
            ..Default::default()
        };
        tweak(&mut net);
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
        cfg.plugin_hooks = PluginHooks {
            time: Some(PluginTime::test()),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            net: Some(net),
            ..Default::default()
        };
        let engine = common::open(cfg);
        Rig {
            dir,
            hosts,
            engine,
            resolver,
            next_req: Mutex::new(1),
        }
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    fn up(&self, ids: &[&str], panels: &[&str]) -> FakeHost {
        let h = self.hosts.recv_timeout(WAIT).expect("a host was launched");
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) =
                h.wait_for(WAIT, |m| matches!(m, ToHost::Load { .. }))
            else {
                panic!("no load")
            };
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers(panels),
                compiled: None,
            });
        }
        for id in ids {
            wait_until(&format!("{id} running"), || {
                self.state(id) == Some(PluginState::Running)
            });
        }
        h
    }

    fn data_dir(&self, id: &str) -> std::path::PathBuf {
        self.dir.path().join("data/plugins").join(id).join("data")
    }

    fn req_id(&self) -> u64 {
        let mut g = self.next_req.lock().unwrap();
        *g += 1;
        *g
    }

    /// Send a request without waiting for the answer.
    fn send(&self, h: &FakeHost, plugin: &str, request: Request) -> u64 {
        let n = self.req_id();
        h.send(&FromHost::Request {
            plugin: PluginId(plugin.into()),
            req: ReqId(n),
            request,
        });
        n
    }

    fn answer(&self, h: &FakeHost, n: u64) -> Result<Reply, HostError> {
        let Some(ToHost::Reply { result, .. }) = h.wait_for(
            WAIT,
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
        ) else {
            panic!("no answer to {n}")
        };
        result
    }

    /// The answers to all of `ids`, whatever the order they come in.
    fn answers(&self, h: &FakeHost, ids: &[u64]) -> HashMap<u64, Result<Reply, HostError>> {
        let mut got = HashMap::new();
        let end = Instant::now() + WAIT;
        while got.len() < ids.len() {
            let left = end.saturating_duration_since(Instant::now());
            let Some(m) = h.recv(left) else {
                panic!("answers missing: got {:?} of {ids:?}", got.keys())
            };
            if let ToHost::Reply { req, result } = m
                && ids.contains(&req.0)
            {
                got.insert(req.0, result);
            }
        }
        got
    }

    fn ask(&self, h: &FakeHost, plugin: &str, request: Request) -> Result<Reply, HostError> {
        let n = self.send(h, plugin, request);
        self.answer(h, n)
    }

    fn fetch(&self, h: &FakeHost, plugin: &str, url: &str) -> Result<Reply, HostError> {
        self.ask(h, plugin, Request::Fetch(get(url)))
    }

    fn strikes(&self, id: &str) -> usize {
        PluginStore::open(&self.dir.path().join("data"))
            .unwrap()
            .strikes(id)
            .len()
    }
}

fn get(url: &str) -> FetchRequest {
    FetchRequest {
        method: HttpMethod::Get,
        url: url.into(),
        headers: vec![],
        body: vec![],
        to_file: None,
    }
}

fn to_file(url: &str, name: &str) -> FetchRequest {
    FetchRequest {
        to_file: Some(name.into()),
        ..get(url)
    }
}

fn url(s: &Server, path: &str) -> String {
    format!("https://{HOST}:{}{path}", s.port())
}

fn ok_server() -> Server {
    let h: Handler = Arc::new(|req, w| {
        respond(w, 200, &[("X-Path", &req.path)], b"hello");
    });
    Server::https(&[HOST], h)
}

fn body_of(r: Result<Reply, HostError>) -> (u16, Vec<u8>) {
    match r {
        Ok(Reply::Fetched { status, body, .. }) => (status, body),
        other => panic!("not a fetched reply: {other:?}"),
    }
}

// ---------------------------------------------------------------- tests

#[test]
fn a_listed_host_is_fetched() {
    let s = ok_server();
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let h = r.up(&[A], &[]);
    let Ok(Reply::Fetched {
        status,
        headers,
        body,
        file_bytes,
    }) = r.fetch(&h, A, &url(&s, "/x?y=1"))
    else {
        panic!("not fetched")
    };
    assert_eq!(status, 200);
    assert_eq!(body, b"hello");
    assert_eq!(file_bytes, None);
    assert!(headers.iter().any(|(k, v)| k == "x-path" && v == "/x?y=1"));
}

/// The kept `plugin.toml` is read again for the list and for the hosts: a
/// top-level key from a later Dhruva must not spoil either.
#[test]
fn an_installed_plugin_with_an_unknown_key_lists_starts_and_fetches() {
    let s = ok_server();
    let r = Rig::new(
        &[Spec {
            extra: "icon = \"icon.svg\"\n",
            ..spec(A)
        }],
        &s.cert_der,
        true,
    );
    let h = r.up(&[A], &[]);
    let list = r.engine.plugins();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Net test");
    assert!(matches!(
        r.fetch(&h, A, &url(&s, "/x")),
        Ok(Reply::Fetched { status: 200, .. })
    ));
}

#[test]
fn unlisted_host_refused() {
    let s = ok_server();
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let h = r.up(&[A], &[]);
    for u in [
        format!("https://other.example.org:{}/", s.port()),
        format!("https://{HOST}.evil.org:{}/", s.port()),
        format!("https://user:pw@{HOST}:{}/", s.port()),
        format!("https://127.0.0.1:{}/", s.port()),
        format!("https://[::1]:{}/", s.port()),
        "ftp://tiles.example.org/".into(),
    ] {
        assert!(
            matches!(
                r.fetch(&h, A, &u),
                Err(HostError::NotAllowed | HostError::InvalidInput(_))
            ),
            "{u}"
        );
    }
    assert!(s.requests().is_empty(), "nothing reached the server");
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn loopback_and_private_refused() {
    let s = ok_server();
    // No test allow: 127.0.0.1 is refused like the rest.
    let r = Rig::new(&[spec(A)], &s.cert_der, false);
    let h = r.up(&[A], &[]);
    for ip in [
        "127.0.0.1",
        "10.0.0.1",
        "192.168.1.1",
        "fe80::1",
        "100.64.0.1",
        "::ffff:10.0.0.1",
    ] {
        r.resolver.set(HOST, &[ip]);
        assert_eq!(
            r.fetch(&h, A, &url(&s, "/")),
            Err(HostError::NotAllowed),
            "{ip}"
        );
    }
    // One bad address among good ones refuses the whole answer.
    r.resolver.set(HOST, &["8.8.8.8", "10.0.0.1"]);
    assert_eq!(r.fetch(&h, A, &url(&s, "/")), Err(HostError::NotAllowed));
    assert!(s.requests().is_empty());
}

#[test]
fn address_forms_that_hide_a_private_address_are_refused() {
    for ip in [
        "::ffff:127.0.0.1",
        "::ffff:192.168.0.9",
        "64:ff9b::a00:1",
        "64:ff9b::c0a8:101",
        "2002:a00:1::1",
        "2002:7f00:1::",
        "2001:0:a00:1::1",
        "0.0.0.0",
        "0.1.2.3",
        "fd00::1",
        "ff02::1",
    ] {
        assert!(!address_allowed(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["8.8.8.8", "2606:4700:4700::1111", "64:ff9b::808:808"] {
        assert!(address_allowed(ip.parse().unwrap()), "{ip}");
    }
    // And end to end: the broker refuses them.
    let s = ok_server();
    let r = Rig::new(&[spec(A)], &s.cert_der, false);
    let h = r.up(&[A], &[]);
    for ip in [
        "::ffff:10.0.0.1",
        "64:ff9b::a00:1",
        "0.0.0.0",
        "2002:a00:1::",
        "2001:0:a00:1::1",
    ] {
        r.resolver.set(HOST, &[ip]);
        assert_eq!(
            r.fetch(&h, A, &url(&s, "/")),
            Err(HostError::NotAllowed),
            "{ip}"
        );
    }
    assert!(s.requests().is_empty());
}

#[test]
fn redirect_to_unlisted_host_refused() {
    let port = Arc::new(Mutex::new(0u16));
    let p2 = port.clone();
    let h: Handler = Arc::new(move |req, w| {
        if req.path == "/r" {
            let loc = format!("https://other.example.org:{}/secret", p2.lock().unwrap());
            respond(w, 302, &[("Location", &loc)], b"");
        } else {
            respond(w, 200, &[], b"reached");
        }
    });
    let s = Server::https(&[HOST, "other.example.org"], h);
    *port.lock().unwrap() = s.port();
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    assert_eq!(
        r.fetch(&host, A, &url(&s, "/r")),
        Err(HostError::NotAllowed)
    );
    assert!(s.requests().iter().all(|q| q.path != "/secret"));
}

#[test]
fn redirect_to_private_address_refused() {
    let port = Arc::new(Mutex::new(0u16));
    let p2 = port.clone();
    let h: Handler = Arc::new(move |req, w| {
        if req.path == "/r" {
            let loc = format!("https://inner.example.org:{}/secret", p2.lock().unwrap());
            respond(w, 302, &[("Location", &loc)], b"");
        } else {
            respond(w, 200, &[], b"reached");
        }
    });
    let s = Server::https(&[HOST, "inner.example.org"], h);
    *port.lock().unwrap() = s.port();
    // The plugin lists both hosts; the second one resolves to the LAN.
    let mut sp = spec(A);
    sp.hosts = vec![HOST, "inner.example.org"];
    let r = Rig::new(&[sp], &s.cert_der, true);
    r.resolver.set("inner.example.org", &["192.168.1.20"]);
    let host = r.up(&[A], &[]);
    assert_eq!(
        r.fetch(&host, A, &url(&s, "/r")),
        Err(HostError::NotAllowed)
    );
    assert!(s.requests().iter().all(|q| q.path != "/secret"));
}

#[test]
fn redirects_are_followed_up_to_five() {
    // /chain/N redirects to /chain/N-1; /chain/0 answers.
    let h: Handler = Arc::new(|req, w| {
        let n: u32 = req.path.trim_start_matches("/chain/").parse().unwrap_or(0);
        if n == 0 {
            respond(w, 200, &[], b"end");
        } else {
            let loc = format!("/chain/{}", n - 1);
            respond(w, 302, &[("Location", &loc)], b"");
        }
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let (st, body) = body_of(r.fetch(&host, A, &url(&s, "/chain/5")));
    assert_eq!((st, body.as_slice()), (200, &b"end"[..]));
    assert_eq!(s.requests().len(), 6);
    let res = r.fetch(&host, A, &url(&s, "/chain/6"));
    assert!(
        matches!(res, Err(HostError::Failed(ref t)) if t.contains("redirect")),
        "{res:?}"
    );
}

#[test]
fn a_redirect_to_http_is_always_refused() {
    let plain = Server::http(Arc::new(|_, w| respond(w, 200, &[], b"plain")));
    let port = plain.port();
    let h: Handler = Arc::new(move |_, w| {
        let loc = format!("http://{HOST}:{port}/x");
        respond(w, 302, &[("Location", &loc)], b"");
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    assert_eq!(r.fetch(&host, A, &url(&s, "/")), Err(HostError::NotAllowed));
    assert!(
        plain.requests().is_empty(),
        "the plain server was never asked"
    );
}

#[test]
fn dns_answer_pinned() {
    let s = ok_server();
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    // The first answer is the good one; every later lookup would give a LAN
    // address. The broker looks once and connects to what it checked.
    *r.resolver.then.lock().unwrap() = VecDeque::from([
        vec!["127.0.0.1".parse().unwrap()],
        vec!["10.0.0.1".parse().unwrap()],
    ]);
    let (st, _) = body_of(r.fetch(&host, A, &url(&s, "/")));
    assert_eq!(st, 200);
    assert_eq!(
        r.resolver.calls.load(Ordering::SeqCst),
        1,
        "one lookup, no second"
    );
    assert_eq!(s.requests().len(), 1);
}

#[test]
fn plain_http_is_always_refused() {
    let plain = Server::http(Arc::new(|_, w| respond(w, 200, &[], b"plain")));
    let r = Rig::new(&[spec(A)], &[], true);
    let host = r.up(&[A], &[]);
    let u = format!("http://{HOST}:{}/", plain.port());
    assert_eq!(r.fetch(&host, A, &u), Err(HostError::NotAllowed));
    assert!(plain.requests().is_empty());
}

#[test]
fn cookies_not_sent() {
    let h: Handler = Arc::new(|_, w| {
        respond(
            w,
            200,
            &[("Set-Cookie", "a=b; Path=/"), ("X-Fine", "1")],
            b"x",
        );
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let Ok(Reply::Fetched { headers, .. }) = r.fetch(&host, A, &url(&s, "/")) else {
        panic!()
    };
    // The plugin is not shown the cookie, and a second request sends none.
    assert!(
        headers
            .iter()
            .all(|(k, _)| !k.eq_ignore_ascii_case("set-cookie"))
    );
    assert!(headers.iter().any(|(k, _)| k == "x-fine"));
    let _ = r.fetch(&host, A, &url(&s, "/"));
    for q in s.requests() {
        assert!(q.header("cookie").is_none(), "{q:?}");
    }
    // A plugin cannot set one itself, nor a Host header.
    for name in [
        "Cookie",
        "cookie",
        "Host",
        "Proxy-Authorization",
        "Content-Length",
    ] {
        let mut f = get(&url(&s, "/"));
        f.headers = vec![(name.into(), "x".into())];
        assert!(
            matches!(
                r.ask(&host, A, Request::Fetch(f)),
                Err(HostError::InvalidInput(_))
            ),
            "{name}"
        );
    }
    assert_eq!(s.requests().len(), 2);
}

#[test]
fn a_post_sends_its_body_and_headers() {
    let h: Handler = Arc::new(|req, w| {
        respond(w, 200, &[], &req.body);
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let f = FetchRequest {
        method: HttpMethod::Post,
        url: url(&s, "/p"),
        headers: vec![
            ("Content-Type".into(), "text/plain".into()),
            ("X-Key".into(), "k1".into()),
        ],
        body: b"payload".to_vec(),
        to_file: None,
    };
    let (st, body) = body_of(r.ask(&host, A, Request::Fetch(f)));
    assert_eq!((st, body.as_slice()), (200, &b"payload"[..]));
    let q = &s.requests()[0];
    assert_eq!(q.method, "POST");
    assert_eq!(q.header("content-type"), Some("text/plain"));
    assert_eq!(q.header("x-key"), Some("k1"));
}

#[test]
fn fifth_concurrent_request_waits() {
    // Each request the server gets says so, then waits for its turn to end.
    let (started_tx, started_rx) = channel::<String>();
    let started_tx = Mutex::new(started_tx);
    let gates: Arc<Mutex<HashMap<String, Receiver<()>>>> = Arc::default();
    let g2 = gates.clone();
    let h: Handler = Arc::new(move |req, w| {
        let gate = g2.lock().unwrap().remove(&req.path).expect("a gate");
        started_tx.lock().unwrap().send(req.path.clone()).unwrap();
        let _ = gate.recv_timeout(WAIT);
        respond(w, 200, &[], req.path.as_bytes());
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let mut open: HashMap<String, Sender<()>> = HashMap::new();
    for i in 0..5 {
        let (tx, rx) = channel();
        let p = format!("/{i}");
        gates.lock().unwrap().insert(p.clone(), rx);
        open.insert(p, tx);
    }
    let ids: Vec<u64> = (0..5)
        .map(|i| r.send(&host, A, Request::Fetch(get(&url(&s, &format!("/{i}"))))))
        .collect();
    // Four run, one waits: the broker's own count, no clocks involved. (The
    // requests come over the socket: they are counted when they have been
    // read, so this waits for that.)
    wait_until("four run and one waits", || {
        r.engine.plugin_fetch_counts(A) == (4, 1)
    });
    let mut first = Vec::new();
    for _ in 0..4 {
        first.push(started_rx.recv_timeout(WAIT).unwrap());
    }
    assert!(
        !first.contains(&"/4".to_string()),
        "the fifth did not start: {first:?}"
    );
    // One ends: the fifth takes its place.
    open.remove(&first[0]).unwrap().send(()).unwrap();
    assert_eq!(started_rx.recv_timeout(WAIT).unwrap(), "/4");
    for (_, tx) in open {
        let _ = tx.send(());
    }
    for (_, a) in r.answers(&host, &ids) {
        assert!(matches!(a, Ok(Reply::Fetched { status: 200, .. })), "{a:?}");
    }
    wait_until("the pool is idle", || {
        r.engine.plugin_fetch_counts(A) == (0, 0)
    });
}

#[test]
fn a_busy_plugin_cannot_starve_another() {
    // A fills its four places and its queue; B's request still runs.
    let (started_tx, started_rx) = channel::<String>();
    let started_tx = Mutex::new(started_tx);
    let (go_tx, go_rx) = channel::<()>();
    let go_rx = Mutex::new(go_rx);
    let h: Handler = Arc::new(move |req, w| {
        started_tx.lock().unwrap().send(req.path.clone()).unwrap();
        if req.path.starts_with("/a") {
            let _ = go_rx.lock().unwrap().recv_timeout(WAIT);
        }
        respond(w, 200, &[], b"ok");
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::new(&[spec(A), spec(B)], &s.cert_der, true);
    let host = r.up(&[A, B], &[]);
    let a: Vec<u64> = (0..6)
        .map(|i| r.send(&host, A, Request::Fetch(get(&url(&s, &format!("/a{i}"))))))
        .collect();
    for _ in 0..4 {
        started_rx.recv_timeout(WAIT).unwrap();
    }
    let b = r.send(&host, B, Request::Fetch(get(&url(&s, "/b"))));
    assert!(matches!(r.answer(&host, b), Ok(Reply::Fetched { .. })));
    for _ in 0..6 {
        let _ = go_tx.send(());
    }
    for (_, a) in r.answers(&host, &a) {
        assert!(a.is_ok(), "{a:?}");
    }
}

#[test]
fn download_counts_against_quota() {
    let h: Handler = Arc::new(|_, w| respond(w, 200, &[], &vec![7u8; 40_000]));
    let s = Server::https(&[HOST], h);
    let mut sp = spec(A);
    sp.storage_bytes = 64 * 1024;
    let r = Rig::new(&[sp], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let dir = r.data_dir(A);
    let ok = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "one.bin")));
    let Ok(Reply::Fetched {
        body,
        file_bytes,
        status,
        ..
    }) = ok
    else {
        panic!("{ok:?}")
    };
    assert_eq!((status, body.len(), file_bytes), (200, 0, Some(40_000)));
    assert_eq!(
        std::fs::read(dir.join("one.bin")).unwrap(),
        vec![7u8; 40_000]
    );
    // A second one does not fit in what is left (24,000 bytes): refused, and
    // nothing is left half written.
    let no = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "two.bin")));
    assert_eq!(no, Err(HostError::TooLarge));
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["one.bin".to_string()]);
    // Taking the file away (through storage: the engine counts what it
    // does) gives the room back.
    assert_eq!(
        r.ask(
            &host,
            A,
            Request::Storage(StorageOp::Remove {
                name: "one.bin".into()
            })
        ),
        Ok(Reply::Done)
    );
    assert!(matches!(
        r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "two.bin"))),
        Ok(Reply::Fetched {
            file_bytes: Some(40_000),
            ..
        })
    ));
}

#[test]
fn a_download_that_runs_past_the_quota_stops_and_leaves_no_part() {
    // No length is announced: only the count of bytes can stop it.
    let (sent_tx, sent_rx) = channel::<()>();
    let sent_tx = Mutex::new(sent_tx);
    let h: Handler = Arc::new(move |_, w| {
        respond_head_open(w, 200);
        for _ in 0..16 {
            if w.write_all(&[1u8; 8192]).is_err() || w.flush().is_err() {
                break;
            }
        }
        let _ = sent_tx.lock().unwrap().send(());
    });
    let s = Server::https(&[HOST], h);
    let mut sp = spec(A);
    sp.storage_bytes = 50_000;
    let r = Rig::new(&[sp], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let res = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "big.bin")));
    assert_eq!(res, Err(HostError::TooLarge));
    let _ = sent_rx.recv_timeout(WAIT);
    assert_eq!(
        std::fs::read_dir(r.data_dir(A)).unwrap().count(),
        0,
        "no .part, no file"
    );
    // A announced length that cannot fit is refused before a byte is written.
    let h2: Handler = Arc::new(|_, w| respond(w, 200, &[], &vec![0u8; 60_000]));
    let s2 = Server::https(&[HOST], h2);
    let mut sp2 = spec(B);
    sp2.storage_bytes = 50_000;
    let r2 = Rig::new(&[sp2], &s2.cert_der, true);
    let host2 = r2.up(&[B], &[]);
    assert_eq!(
        r2.ask(&host2, B, Request::Fetch(to_file(&url(&s2, "/"), "x.bin"))),
        Err(HostError::TooLarge)
    );
    assert_eq!(std::fs::read_dir(r2.data_dir(B)).unwrap().count(), 0);
}

#[test]
fn to_file_names_that_could_escape_are_refused() {
    let s = ok_server();
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let long = "x".repeat(129);
    for bad in [
        "../x",
        "a/b",
        "/etc/passwd",
        "a\\b",
        "..",
        ".hidden",
        "a\0b",
        "a\nb",
        "a\u{7f}b",
        "",
        &long,
    ] {
        let res = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), bad)));
        assert!(
            matches!(res, Err(HostError::InvalidInput(_))),
            "{bad:?}: {res:?}"
        );
    }
    assert!(s.requests().is_empty(), "no name got as far as the network");
    assert_eq!(std::fs::read_dir(r.data_dir(A)).unwrap().count(), 0);
    assert!(!r.dir.path().join("data/plugins").join(A).join("x").exists());
    // A fine name works.
    assert!(
        r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "fine.bin")))
            .is_ok()
    );
}

#[test]
fn a_link_the_plugin_planted_cannot_redirect_the_write() {
    let s = ok_server();
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let dir = r.data_dir(A);
    let outside = r.dir.path().join("outside.txt");
    std::fs::write(&outside, b"precious").unwrap();
    // A link where the `.part` goes, and a link where the file goes.
    std::os::unix::fs::symlink(&outside, dir.join("a.bin.part")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("b.bin")).unwrap();
    // A dangling one too.
    std::os::unix::fs::symlink(r.dir.path().join("nowhere"), dir.join("c.bin.part")).unwrap();
    for n in ["a.bin", "b.bin", "c.bin"] {
        let res = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), n)));
        assert!(res.is_ok(), "{n}: {res:?}");
    }
    assert_eq!(std::fs::read(&outside).unwrap(), b"precious");
    assert!(!r.dir.path().join("nowhere").exists());
    for n in ["a.bin", "b.bin", "c.bin"] {
        let md = std::fs::symlink_metadata(dir.join(n)).unwrap();
        assert!(md.file_type().is_file(), "{n} is a plain file now");
        assert_eq!(std::fs::read(dir.join(n)).unwrap(), b"hello");
    }
    assert!(!dir.join("a.bin.part").exists() && !dir.join("c.bin.part").exists());
}

#[test]
fn quota_zero_has_no_folder_so_to_file_is_refused() {
    let s = ok_server();
    let mut sp = spec(A);
    sp.storage_bytes = 0;
    let r = Rig::new(&[sp], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let res = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "x.bin")));
    assert_eq!(res, Err(HostError::NotAllowed));
    assert!(
        !r.dir
            .path()
            .join("data/plugins")
            .join(A)
            .join("data")
            .exists()
    );
    assert!(s.requests().is_empty());
    // In memory it still works.
    assert!(matches!(
        r.fetch(&host, A, &url(&s, "/")),
        Ok(Reply::Fetched { .. })
    ));
}

#[test]
fn switch_off_mid_download_cleans_up() {
    let (half_tx, half_rx) = channel::<()>();
    let (go_tx, go_rx) = channel::<()>();
    let half_tx = Mutex::new(half_tx);
    let go_rx = Mutex::new(go_rx);
    let gated = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let g2 = gated.clone();
    let h: Handler = Arc::new(move |_, w| {
        let _ =
            w.write_all(b"HTTP/1.1 200 X\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n");
        let first = if g2.load(Ordering::SeqCst) {
            30_000
        } else {
            100_000
        };
        let _ = w.write_all(&vec![9u8; first]);
        let _ = w.flush();
        if g2.load(Ordering::SeqCst) {
            half_tx.lock().unwrap().send(()).unwrap();
            let _ = go_rx.lock().unwrap().recv_timeout(WAIT);
            let _ = w.write_all(&[9u8; 70_000]);
            let _ = w.flush();
        }
    });
    let s = Server::https(&[HOST], h);
    // Room for one 100 KB download and not two: a hold that leaked would
    // show as the second one failing.
    let mut sp = spec(A);
    sp.storage_bytes = 120_000;
    let r = Rig::new(&[sp], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let n = r.send(&host, A, Request::Fetch(to_file(&url(&s, "/"), "map.bin")));
    half_rx.recv_timeout(WAIT).unwrap();
    // The switch goes off while the rest is still to come.
    r.engine.plugins_set_internet(false).unwrap();
    go_tx.send(()).unwrap();
    let res = r.answer(&host, n);
    assert_eq!(res, Err(HostError::NotAllowed));
    assert_eq!(
        std::fs::read_dir(r.data_dir(A)).unwrap().count(),
        0,
        "the .part is gone"
    );
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert_eq!(r.strikes(A), 0);
    // The quota is right: with the switch on again the same download fits.
    gated.store(false, Ordering::SeqCst);
    r.engine.plugins_set_internet(true).unwrap();
    let ok = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "map.bin")));
    assert!(
        matches!(
            ok,
            Ok(Reply::Fetched {
                file_bytes: Some(100_000),
                ..
            })
        ),
        "{ok:?}"
    );
}

#[test]
fn a_connection_that_breaks_mid_download_leaves_no_part() {
    // The network goes: the server announces 100 KB, sends 30 KB and ends.
    let broken = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let b2 = broken.clone();
    let h: Handler = Arc::new(move |_, w| {
        let _ =
            w.write_all(b"HTTP/1.1 200 X\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n");
        let n = if b2.load(Ordering::SeqCst) {
            30_000
        } else {
            100_000
        };
        let _ = w.write_all(&vec![9u8; n]);
        let _ = w.flush();
    });
    let s = Server::https(&[HOST], h);
    let mut sp = spec(A);
    sp.storage_bytes = 120_000;
    let r = Rig::new(&[sp], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let res = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "map.bin")));
    assert!(
        matches!(res, Err(HostError::Failed(_) | HostError::Unavailable(_))),
        "{res:?}"
    );
    assert_eq!(
        std::fs::read_dir(r.data_dir(A)).unwrap().count(),
        0,
        "no .part"
    );
    assert_eq!(r.state(A), Some(PluginState::Running));
    // Nothing is held back: the network is back and the whole 100 KB fits.
    broken.store(false, Ordering::SeqCst);
    let ok = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "map.bin")));
    assert!(
        matches!(
            ok,
            Ok(Reply::Fetched {
                file_bytes: Some(100_000),
                ..
            })
        ),
        "{ok:?}"
    );
}

#[test]
fn the_broker_is_unused_while_the_internet_switch_is_off() {
    let s = ok_server();
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    r.engine.plugins_set_internet(false).unwrap();
    let res = r.fetch(&host, A, &url(&s, "/"));
    assert_eq!(res, Err(HostError::NotAllowed));
    assert_eq!(
        r.resolver.calls.load(Ordering::SeqCst),
        0,
        "not even a lookup"
    );
    assert!(s.requests().is_empty());
    // Everything else still works.
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert_eq!(r.strikes(A), 0);
    r.engine.plugins_set_internet(true).unwrap();
    assert!(matches!(
        r.fetch(&host, A, &url(&s, "/")),
        Ok(Reply::Fetched { .. })
    ));
}

#[test]
fn a_revoked_permission_stops_the_next_request() {
    let s = ok_server();
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    assert!(r.fetch(&host, A, &url(&s, "/")).is_ok());
    r.engine
        .plugin_revoke(A, Permission::Network, true)
        .unwrap();
    let res = r.fetch(&host, A, &url(&s, "/"));
    assert_eq!(res, Err(HostError::NotAllowed));
}

#[test]
fn a_big_reply_in_memory_is_refused_and_one_that_fits_is_not() {
    let big = dhruva_engine::plugins::net::MEMORY_BODY_MAX;
    let h: Handler = Arc::new(move |req, w| {
        let n = if req.path == "/fits" { big } else { big + 1 };
        respond(w, 200, &[], &vec![3u8; n]);
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let (_, b) = body_of(r.fetch(&host, A, &url(&s, "/fits")));
    assert_eq!(b.len(), big);
    assert_eq!(
        r.fetch(&host, A, &url(&s, "/over")),
        Err(HostError::TooLarge)
    );
    // The smaller of the two limits is the one in force.
    assert!(big < MAX_FETCHED_BODY && big + 2 * 1024 <= MAX_HOST_MSG_BODY);
}

#[test]
fn picked_file_is_read_only_and_only_that_file() {
    let r = Rig::new(
        &[Spec {
            perms: &[Permission::Files],
            hosts: vec![],
            ..spec(A)
        }],
        &[],
        true,
    );
    let host = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    let picked = r.dir.path().join("chart notes.txt");
    std::fs::write(&picked, b"the one file").unwrap();
    std::fs::write(r.dir.path().join("other.txt"), b"not this").unwrap();
    let ev = |rx: &std::sync::mpsc::Receiver<EngineEvent>| -> Option<(u64, String, Vec<String>)> {
        let end = Instant::now() + WAIT;
        while Instant::now() < end {
            if let Ok(EngineEvent::Plugins(PluginEvent::PickFile {
                plugin,
                req,
                title,
                extensions,
            })) = rx.recv_timeout(Duration::from_millis(50))
            {
                assert_eq!(plugin, A);
                return Some((req, title, extensions));
            }
        }
        None
    };
    // A person picks a file.
    let n = r.send(
        &host,
        A,
        Request::PickFile {
            title: "Pick a chart".into(),
            extensions: vec!["txt".into()],
        },
    );
    let (req, title, exts) = ev(&rx).expect("the app is asked");
    assert_eq!(title, "Pick a chart");
    assert_eq!(exts, vec!["txt".to_string()]);
    r.engine.plugin_file_picked(req, Some(picked.clone()));
    let Ok(Reply::Picked {
        pick,
        name,
        size_bytes,
    }) = r.answer(&host, n)
    else {
        panic!("a picked file is answered by number")
    };
    // Its name (not its path) and size; no handle goes to the host.
    assert_eq!(name, "chart notes.txt");
    assert_eq!(size_bytes, 12);
    assert_eq!(
        r.ask(
            &host,
            A,
            Request::PickedRead {
                pick,
                offset: 4,
                len: 100
            }
        ),
        Ok(Reply::Bytes(b"one file".to_vec()))
    );
    assert_eq!(
        r.ask(
            &host,
            A,
            Request::PickedRead {
                pick,
                offset: 100,
                len: 10
            }
        ),
        Ok(Reply::Bytes(vec![]))
    );
    assert_eq!(
        r.ask(
            &host,
            A,
            Request::PickedRead {
                pick: pick + 1000,
                offset: 0,
                len: 1
            }
        ),
        Err(HostError::InvalidInput("no such picked file".into()))
    );
    // The answer of an app for a request nobody made does nothing.
    r.engine
        .plugin_file_picked(req, Some(r.dir.path().join("other.txt")));
    r.engine
        .plugin_file_picked(999, Some(r.dir.path().join("other.txt")));
    r.engine.plugins_barrier();
    assert_eq!(
        host.count(|m| matches!(
            m,
            ToHost::Reply {
                result: Ok(Reply::Picked { .. }),
                ..
            }
        )),
        1
    );
    // Cancelled.
    let n = r.send(
        &host,
        A,
        Request::PickFile {
            title: "t".into(),
            extensions: vec![],
        },
    );
    let (req, _, _) = ev(&rx).unwrap();
    r.engine.plugin_file_picked(req, None);
    assert_eq!(r.answer(&host, n), Ok(Reply::Cancelled));
    // Not a plain file: a folder, a link, a missing file. Each is an error
    // answer, never a handle.
    let link = r.dir.path().join("link.txt");
    std::os::unix::fs::symlink(&picked, &link).unwrap();
    for bad in [
        r.dir.path().to_path_buf(),
        link,
        r.dir.path().join("missing"),
    ] {
        let n = r.send(
            &host,
            A,
            Request::PickFile {
                title: "t".into(),
                extensions: vec![],
            },
        );
        let (req, _, _) = ev(&rx).unwrap();
        r.engine.plugin_file_picked(req, Some(bad.clone()));
        assert!(
            matches!(r.answer(&host, n), Err(HostError::Failed(_))),
            "{bad:?}"
        );
    }
    // Only one picker at a time for a plugin.
    let first = r.send(
        &host,
        A,
        Request::PickFile {
            title: "t".into(),
            extensions: vec![],
        },
    );
    let (req, _, _) = ev(&rx).unwrap();
    let second = r.send(
        &host,
        A,
        Request::PickFile {
            title: "t".into(),
            extensions: vec![],
        },
    );
    assert_eq!(r.answer(&host, second), Err(HostError::Busy));
    r.engine.plugin_file_picked(req, None);
    assert_eq!(r.answer(&host, first), Ok(Reply::Cancelled));
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn a_picked_handle_from_the_app_must_be_a_read_only_plain_file() {
    let r = Rig::new(
        &[Spec {
            perms: &[Permission::Files],
            hosts: vec![],
            ..spec(A)
        }],
        &[],
        true,
    );
    let host = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    let p = r.dir.path().join("f.txt");
    std::fs::write(&p, b"abc").unwrap();
    let next = |rx: &std::sync::mpsc::Receiver<EngineEvent>| {
        let end = Instant::now() + WAIT;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(EngineEvent::Plugins(PluginEvent::PickFile { req, .. })) => return req,
                Ok(_) => {}
                Err(_) => panic!("the app was never asked to pick a file"),
            }
        }
    };
    let ask = || {
        r.send(
            &host,
            A,
            Request::PickFile {
                title: "t".into(),
                extensions: vec![],
            },
        )
    };
    // Read-only: fine, whatever the offset the app left it at.
    let n = ask();
    let req = next(&rx);
    let mut f = std::fs::File::open(&p).unwrap();
    std::io::Seek::seek(&mut f, std::io::SeekFrom::End(0)).unwrap();
    r.engine.plugin_file_picked_fd(req, f.into());
    let Ok(Reply::Picked { pick, name, .. }) = r.answer(&host, n) else {
        panic!()
    };
    assert_eq!(name, "f.txt", "the name the system shows for the handle");
    assert_eq!(
        r.ask(
            &host,
            A,
            Request::PickedRead {
                pick,
                offset: 0,
                len: 10
            }
        ),
        Ok(Reply::Bytes(b"abc".to_vec()))
    );
    // Writable: refused.
    let n = ask();
    let req = next(&rx);
    let w = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&p)
        .unwrap();
    r.engine.plugin_file_picked_fd(req, w.into());
    assert!(matches!(r.answer(&host, n), Err(HostError::Failed(_))));
    // A pipe: refused.
    let n = ask();
    let req = next(&rx);
    let mut fds = [0i32; 2];
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    let (rd, wr) = unsafe {
        use std::os::fd::FromRawFd;
        (
            std::os::fd::OwnedFd::from_raw_fd(fds[0]),
            std::os::fd::OwnedFd::from_raw_fd(fds[1]),
        )
    };
    r.engine.plugin_file_picked_fd(req, rd);
    assert!(matches!(r.answer(&host, n), Err(HostError::Failed(_))));
    drop(wr);
}

/// A person's pick, answered, for a test that only needs the number.
fn pick_one(
    r: &Rig,
    host: &FakeHost,
    rx: &std::sync::mpsc::Receiver<EngineEvent>,
    path: &std::path::Path,
) -> Result<Reply, HostError> {
    let n = r.send(
        host,
        A,
        Request::PickFile {
            title: "t".into(),
            extensions: vec![],
        },
    );
    let end = Instant::now() + WAIT;
    let req = loop {
        let left = end.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(EngineEvent::Plugins(PluginEvent::PickFile { req, .. })) => break req,
            Ok(_) => {}
            Err(_) => panic!("the app was never asked"),
        }
    };
    r.engine.plugin_file_picked(req, Some(path.to_path_buf()));
    r.answer(host, n)
}

#[test]
fn at_most_four_picked_files_are_open_and_a_drop_frees_a_slot() {
    let r = Rig::new(
        &[Spec {
            perms: &[Permission::Files],
            hosts: vec![],
            ..spec(A)
        }],
        &[],
        true,
    );
    let host = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    let p = r.dir.path().join("f.txt");
    std::fs::write(&p, b"abc").unwrap();
    let mut picks = vec![];
    for _ in 0..4 {
        let Ok(Reply::Picked { pick, .. }) = pick_one(&r, &host, &rx, &p) else {
            panic!()
        };
        picks.push(pick);
    }
    wait_until("four picked files are open", || {
        r.engine.plugin_picked_open(A) == 4
    });
    // The fifth is refused before the picker is shown.
    let n = r.send(
        &host,
        A,
        Request::PickFile {
            title: "t".into(),
            extensions: vec![],
        },
    );
    assert!(matches!(r.answer(&host, n), Err(HostError::Unavailable(_))));
    // A drop gets no answer and frees the slot.
    host.send(&FromHost::Request {
        plugin: PluginId(A.into()),
        req: ReqId(0),
        request: Request::PickedClose { pick: picks[0] },
    });
    wait_until("the slot is free", || r.engine.plugin_picked_open(A) == 3);
    assert!(matches!(
        pick_one(&r, &host, &rx, &p),
        Ok(Reply::Picked { .. })
    ));
    // The rest are read in parts and equal the file.
    let big = r.dir.path().join("big.bin");
    let data: Vec<u8> = (0..(2 * 1024 * 1024 + 123))
        .map(|i| (i % 251) as u8)
        .collect();
    std::fs::write(&big, &data).unwrap();
    host.send(&FromHost::Request {
        plugin: PluginId(A.into()),
        req: ReqId(0),
        request: Request::PickedClose { pick: picks[1] },
    });
    wait_until("another slot", || r.engine.plugin_picked_open(A) == 3);
    let Ok(Reply::Picked {
        pick, size_bytes, ..
    }) = pick_one(&r, &host, &rx, &big)
    else {
        panic!()
    };
    assert_eq!(size_bytes, data.len() as u64);
    let mut got = vec![];
    while (got.len() as u64) < size_bytes {
        let Ok(Reply::Bytes(part)) = r.ask(
            &host,
            A,
            Request::PickedRead {
                pick,
                offset: got.len() as u64,
                len: u32::MAX,
            },
        ) else {
            panic!()
        };
        assert!(part.len() <= MAX_FILE_PART_BYTES && !part.is_empty());
        got.extend(part);
    }
    assert_eq!(got, data);
}

#[test]
fn a_picked_file_is_not_read_once_the_files_permission_is_revoked() {
    let r = Rig::new(
        &[Spec {
            perms: &[Permission::Files],
            hosts: vec![],
            ..spec(A)
        }],
        &[],
        true,
    );
    let host = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    let p = r.dir.path().join("f.txt");
    std::fs::write(&p, b"abc").unwrap();
    let Ok(Reply::Picked {
        pick, size_bytes, ..
    }) = pick_one(&r, &host, &rx, &p)
    else {
        panic!()
    };
    assert_eq!(size_bytes, 3);
    let read = Request::PickedRead {
        pick,
        offset: 0,
        len: 10,
    };
    assert_eq!(
        r.ask(&host, A, read.clone()),
        Ok(Reply::Bytes(b"abc".to_vec()))
    );
    r.engine.plugin_revoke(A, Permission::Files, true).unwrap();
    assert_eq!(r.ask(&host, A, read), Err(HostError::NotAllowed));
}

#[test]
fn picked_files_are_closed_when_the_plugin_stops() {
    let r = Rig::new(
        &[Spec {
            perms: &[Permission::Files],
            hosts: vec![],
            ..spec(A)
        }],
        &[],
        true,
    );
    let host = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    let p = r.dir.path().join("f.txt");
    std::fs::write(&p, b"abc").unwrap();
    assert!(matches!(
        pick_one(&r, &host, &rx, &p),
        Ok(Reply::Picked { .. })
    ));
    wait_until("the picked file is open", || {
        r.engine.plugin_picked_open(A) == 1
    });
    r.engine.plugin_set_on(A, false).unwrap();
    wait_until("closed with the plugin", || {
        r.engine.plugin_picked_open(A) == 0
    });
}

#[test]
fn cancel_job_reaches_plugin_flag() {
    let r = Rig::new(&[spec(A)], &[], true);
    let host = r.up(&[A], &[]);
    r.engine.plugin_cancel_job(A, 42);
    let m = host.wait_for(WAIT, |m| matches!(m, ToHost::Cancel { .. }));
    assert_eq!(
        m,
        Some(ToHost::Cancel {
            plugin: PluginId(A.into()),
            job: 42
        })
    );
    // Nothing for a plugin that is not running.
    r.engine.plugin_set_on(A, false).unwrap();
    r.engine.plugins_barrier();
    r.engine.plugin_cancel_job(A, 43);
    r.engine.plugins_barrier();
    assert_eq!(
        host.count(|m| matches!(m, ToHost::Cancel { job: 43, .. })),
        0
    );
}

#[test]
fn cancel_is_not_queued_behind_a_running_call() {
    let r = Rig::new(&[spec(A)], &[], true);
    let host = r.up(&[A], &[]);
    r.engine.plugin_test_start_job(A, 7, "spin");
    let Some(ToHost::Call {
        id,
        call: Call::Job { job: 7, .. },
        ..
    }) = host.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Job { .. },
                ..
            }
        )
    })
    else {
        panic!("no job call")
    };
    // The job ignores everything and never answers. Panel actions and events
    // for the plugin wait behind it, and the cancel does not.
    r.engine.plugin_cancel_job(A, 7);
    let m = host.wait_for(WAIT, |m| matches!(m, ToHost::Cancel { .. }));
    assert!(matches!(m, Some(ToHost::Cancel { job: 7, .. })));
    // The job call is still running: the host has not answered it.
    host.send(&FromHost::CallDone {
        id,
        result: Ok(CallOutput::Done),
    });
}

#[test]
fn progress_becomes_a_node_update_in_the_panel() {
    let r = Rig::new(&[spec(A)], &[], true);
    let host = r.up(&[A], &["main"]);
    let tree = UiNode::new(
        "root",
        UiKind::Column,
        vec![
            UiNode::new(
                "bar",
                UiKind::Progress {
                    job: Some(5),
                    fraction: None,
                    text: "starting".into(),
                },
                vec![],
            ),
            UiNode::new(
                "other",
                UiKind::Progress {
                    job: Some(6),
                    fraction: None,
                    text: "other job".into(),
                },
                vec![],
            ),
        ],
    );
    assert_eq!(
        r.ask(
            &host,
            A,
            Request::SetPanel {
                panel: "main".into(),
                tree
            }
        ),
        Ok(Reply::Done)
    );
    let bar = |r: &Rig, id: &str| {
        let t = r.engine.plugin_panel(A, "main").unwrap();
        t.children.iter().find(|c| c.id == id).unwrap().kind.clone()
    };
    assert_eq!(
        r.ask(
            &host,
            A,
            Request::Progress {
                job: 5,
                fraction: Some(0.25),
                text: "a quarter".into()
            }
        ),
        Ok(Reply::Done)
    );
    assert_eq!(
        bar(&r, "bar"),
        UiKind::Progress {
            job: Some(5),
            fraction: Some(0.25),
            text: "a quarter".into()
        }
    );
    // The other job's bar is not touched, and a job with no bar is ignored.
    assert_eq!(
        bar(&r, "other"),
        UiKind::Progress {
            job: Some(6),
            fraction: None,
            text: "other job".into()
        }
    );
    assert_eq!(
        r.ask(
            &host,
            A,
            Request::Progress {
                job: 99,
                fraction: Some(0.5),
                text: "x".into()
            }
        ),
        Ok(Reply::Done)
    );
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn a_plugin_turned_off_mid_request_gets_no_answer_and_leaves_no_part() {
    let (half_tx, half_rx) = channel::<()>();
    let (go_tx, go_rx) = channel::<()>();
    let half_tx = Mutex::new(half_tx);
    let go_rx = Mutex::new(go_rx);
    let h: Handler = Arc::new(move |_, w| {
        let _ =
            w.write_all(b"HTTP/1.1 200 X\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n");
        let _ = w.write_all(&[9u8; 30_000]);
        let _ = w.flush();
        half_tx.lock().unwrap().send(()).unwrap();
        let _ = go_rx.lock().unwrap().recv_timeout(WAIT);
        let _ = w.write_all(&[9u8; 70_000]);
        let _ = w.flush();
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::new(&[spec(A)], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let n = r.send(&host, A, Request::Fetch(to_file(&url(&s, "/"), "map.bin")));
    half_rx.recv_timeout(WAIT).unwrap();
    r.engine.plugin_set_on(A, false).unwrap();
    r.engine.plugins_barrier();
    go_tx.send(()).unwrap();
    wait_until("the download ended", || {
        r.engine.plugin_fetch_counts(A) == (0, 0)
    });
    assert_eq!(std::fs::read_dir(r.data_dir(A)).unwrap().count(), 0);
    assert_eq!(
        host.count(|m| matches!(m, ToHost::Reply { req, .. } if req.0 == n)),
        0
    );
}

// ---------------------------------------------------------------- fix round 1

#[test]
fn the_devices_own_addresses_and_their_prefixes_are_refused() {
    let ip = |s: &str| -> IpAddr { s.parse().unwrap() };
    let ifs = vec![
        (ip("2001:4860:4860::1234"), 64),
        (ip("203.0.113.0"), 32),
        (ip("198.51.100.9"), 24),
        (ip("127.0.0.1"), 8),
    ];
    for yes in [
        "2001:4860:4860::1234",
        "2001:4860:4860::99",
        "2001:4860:4860:0:ffff:ffff:ffff:ffff",
        "203.0.113.0",
        "198.51.100.200",
        "127.0.0.1",
        "::ffff:198.51.100.7",
    ] {
        assert!(is_device_address(ip(yes), &ifs), "{yes} is the device's");
    }
    for no in [
        "2001:4860:4861::1",
        "2606:4700:4700::1111",
        "203.0.113.1",
        "198.51.101.1",
        "8.8.8.8",
    ] {
        assert!(!is_device_address(ip(no), &ifs), "{no} is not");
    }
    // A prefix of length 0 would be everything: it is not taken as one.
    assert!(!is_device_address(ip("8.8.8.8"), &[(ip("10.0.0.2"), 0)]));
}

#[test]
fn an_answer_that_is_the_device_itself_is_refused_before_any_connection() {
    let s = ok_server();
    // The device "has" 127.0.0.77/24; the test server is on 127.0.0.1, in
    // that prefix. The test settings let loopback through the address rule,
    // so only the device rule stops it.
    let r = Rig::build(&[spec(A)], &s.cert_der, true, |n| {
        n.interfaces = Some(vec![("127.0.0.77".parse().unwrap(), 24)]);
    });
    let h = r.up(&[A], &[]);
    assert_eq!(r.fetch(&h, A, &url(&s, "/")), Err(HostError::NotAllowed));
    assert!(s.requests().is_empty());
    assert_eq!(
        s.connections.load(Ordering::SeqCst),
        0,
        "not even a connect"
    );
}

#[test]
fn the_device_list_is_looked_at_again_for_every_request() {
    let s = ok_server();
    let r = Rig::build(&[spec(A)], &s.cert_der, true, |n| {
        n.interfaces = Some(vec![]);
    });
    let h = r.up(&[A], &[]);
    assert!(r.fetch(&h, A, &url(&s, "/")).is_ok());
    // A different (real) list is read each time: with the system's own list
    // 127.0.0.1 is the device's loopback and refused.
    let r2 = Rig::build(&[spec(A)], &s.cert_der, true, |n| n.interfaces = None);
    let h2 = r2.up(&[A], &[]);
    assert_eq!(r2.fetch(&h2, A, &url(&s, "/")), Err(HostError::NotAllowed));
}

#[test]
fn a_connect_that_fails_always_says_the_same_thing() {
    // Nothing listens here.
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let s = ok_server();
    // No roots: the server's certificate is not trusted.
    let r = Rig::new(&[spec(A)], &[], true);
    let h = r.up(&[A], &[]);
    let same = Err(HostError::Failed("could not connect".into()));
    // Refused by the other side.
    assert_eq!(r.fetch(&h, A, &format!("https://{HOST}:{closed}/")), same);
    // A handshake that fails.
    assert_eq!(r.fetch(&h, A, &url(&s, "/")), same);
}

#[test]
fn no_name_lookup_is_no_internet() {
    let r = Rig::new(&[spec(A)], &[], true);
    let h = r.up(&[A], &[]);
    // A name that is nowhere.
    r.resolver.map.lock().unwrap().insert(HOST.into(), vec![]);
    let none = Err(HostError::Offline);
    assert_eq!(r.fetch(&h, A, &format!("https://{HOST}/")), none);
}

#[test]
fn a_silent_connect_is_a_time_out() {
    // Connections are taken and nothing is ever said.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let r = Rig::build(&[spec(A)], &[], true, |n| {
        n.connect_timeout = Some(Duration::from_millis(300));
    });
    let h = r.up(&[A], &[]);
    let late = Err(HostError::TimedOut);
    assert_eq!(r.fetch(&h, A, &format!("https://{HOST}:{port}/")), late);
    drop(l);
}

#[test]
fn only_port_443_is_open() {
    let s = ok_server();
    let r = Rig::build(&[spec(A)], &s.cert_der, true, |n| n.any_port = false);
    let h = r.up(&[A], &[]);
    for u in [
        url(&s, "/"),
        format!("https://{HOST}:8443/"),
        format!("https://{HOST}:80/"),
        format!("https://{HOST}:22/"),
    ] {
        assert_eq!(r.fetch(&h, A, &u), Err(HostError::NotAllowed), "{u}");
    }
    assert!(s.requests().is_empty());
    // 443 itself is not refused by the rule (nothing answers there, so the
    // connect fails the same way as any other).
    assert_ne!(
        r.fetch(&h, A, &format!("https://{HOST}:443/")),
        Err(HostError::NotAllowed)
    );
}

#[test]
fn parallel_downloads_cannot_pass_the_quota_between_them() {
    // Two downloads start together (both see an empty folder). The first
    // ends and keeps 40,000 bytes; the second has no length, 80,000 are
    // coming, and 40,000 + 80,000 is more than the 100,000 allowed.
    let (a_half_tx, a_half_rx) = channel::<()>();
    let (b_half_tx, b_half_rx) = channel::<()>();
    let (go_a_tx, go_a_rx) = channel::<()>();
    let (go_b_tx, go_b_rx) = channel::<()>();
    let a_half_tx = Mutex::new(a_half_tx);
    let b_half_tx = Mutex::new(b_half_tx);
    let go_a_rx = Mutex::new(go_a_rx);
    let go_b_rx = Mutex::new(go_b_rx);
    let h: Handler = Arc::new(move |req, w| {
        if req.path == "/a" {
            let _ = w
                .write_all(b"HTTP/1.1 200 X\r\nContent-Length: 40000\r\nConnection: close\r\n\r\n");
            let _ = w.write_all(&[1u8; 10_000]);
            let _ = w.flush();
            a_half_tx.lock().unwrap().send(()).unwrap();
            let _ = go_a_rx.lock().unwrap().recv_timeout(WAIT);
            let _ = w.write_all(&[1u8; 30_000]);
        } else {
            respond_head_open(w, 200);
            let _ = w.write_all(&[2u8; 10_000]);
            let _ = w.flush();
            b_half_tx.lock().unwrap().send(()).unwrap();
            let _ = go_b_rx.lock().unwrap().recv_timeout(WAIT);
            for _ in 0..7 {
                if w.write_all(&[2u8; 10_000]).is_err() || w.flush().is_err() {
                    break;
                }
            }
        }
        let _ = w.flush();
    });
    let s = Server::https(&[HOST], h);
    let mut sp = spec(A);
    sp.storage_bytes = 100_000;
    let r = Rig::new(&[sp], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let na = r.send(&host, A, Request::Fetch(to_file(&url(&s, "/a"), "a.bin")));
    let nb = r.send(&host, A, Request::Fetch(to_file(&url(&s, "/b"), "b.bin")));
    a_half_rx.recv_timeout(WAIT).unwrap();
    b_half_rx.recv_timeout(WAIT).unwrap();
    go_a_tx.send(()).unwrap();
    assert!(
        matches!(
            r.answer(&host, na),
            Ok(Reply::Fetched {
                file_bytes: Some(40_000),
                ..
            })
        ),
        "the first one is whole"
    );
    go_b_tx.send(()).unwrap();
    assert_eq!(r.answer(&host, nb), Err(HostError::TooLarge));
    let total: u64 = std::fs::read_dir(r.data_dir(A))
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    assert_eq!(total, 40_000, "only a.bin is left, and it fits");
    wait_until("the downloads ended", || {
        r.engine.plugin_fetch_counts(A) == (0, 0)
    });
}

#[test]
fn four_parallel_downloads_that_fit_are_all_whole() {
    let h: Handler = Arc::new(|_, w| respond(w, 200, &[], &vec![5u8; 20_000]));
    let s = Server::https(&[HOST], h);
    let mut sp = spec(A);
    // Four files of 20,000 B and 4 KiB each, and room for a fifth.
    sp.storage_bytes = 130_000;
    let r = Rig::new(&[sp], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let ids: Vec<u64> = (0..4)
        .map(|i| {
            r.send(
                &host,
                A,
                Request::Fetch(to_file(&url(&s, "/"), &format!("f{i}.bin"))),
            )
        })
        .collect();
    for (_, res) in r.answers(&host, &ids) {
        assert!(
            matches!(
                res,
                Ok(Reply::Fetched {
                    file_bytes: Some(20_000),
                    ..
                })
            ),
            "{res:?}"
        );
    }
    wait_until("the downloads ended", || {
        r.engine.plugin_fetch_counts(A) == (0, 0)
    });
    // Nothing is held back once they are done: a fifth fits in what is left.
    let ok = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "f4.bin")));
    assert!(matches!(ok, Ok(Reply::Fetched { .. })), "{ok:?}");
}

#[test]
fn a_file_called_part_is_never_the_plugins_own() {
    // `.part` is what a download is written to: storage refuses the name
    // (and a download that names one), and a stray one is swept at start.
    let h: Handler = Arc::new(|_, w| respond(w, 200, &[], &vec![5u8; 40_000]));
    let s = Server::https(&[HOST], h);
    let mut sp = spec(A);
    sp.storage_bytes = 64 * 1024;
    let r = Rig::new(&[sp], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let res = r.ask(&host, A, Request::Fetch(to_file(&url(&s, "/"), "one.part")));
    assert!(matches!(res, Err(HostError::InvalidInput(_))), "{res:?}");
    let res = r.ask(
        &host,
        A,
        Request::Storage(StorageOp::Write {
            name: "mine.part".into(),
            offset: 0,
            data: vec![1],
        }),
    );
    assert!(matches!(res, Err(HostError::InvalidInput(_))), "{res:?}");
}

#[test]
fn a_download_that_is_measuring_is_already_running_for_the_quota() {
    // B has measured the folder (empty) and waits; A starts, ends whole and
    // is gone. What A kept must stay counted for B: B's 80,000 B and A's
    // 40,000 B are more than the 100,000 B allowed.
    let (entered_tx, entered_rx) = channel::<()>();
    let (release_tx, release_rx) = channel::<()>();
    let entered_tx = Mutex::new(entered_tx);
    let release_rx = Mutex::new(release_rx);
    let h: Handler = Arc::new(|req, w| {
        if req.path == "/a" {
            respond(w, 200, &[], &vec![1u8; 40_000]);
        } else {
            respond_head_open(w, 200);
            for _ in 0..8 {
                if w.write_all(&[2u8; 10_000]).is_err() || w.flush().is_err() {
                    break;
                }
            }
        }
    });
    let s = Server::https(&[HOST], h);
    let mut sp = spec(A);
    sp.storage_bytes = 100_000;
    let r = Rig::build(&[sp], &s.cert_der, true, |n| {
        n.after_scan = Some(Arc::new(move |name| {
            if name == "b.bin" {
                entered_tx.lock().unwrap().send(()).unwrap();
                let _ = release_rx.lock().unwrap().recv_timeout(WAIT);
            }
        }));
    });
    let host = r.up(&[A], &[]);
    let nb = r.send(&host, A, Request::Fetch(to_file(&url(&s, "/b"), "b.bin")));
    entered_rx.recv_timeout(WAIT).unwrap();
    let na = r.send(&host, A, Request::Fetch(to_file(&url(&s, "/a"), "a.bin")));
    assert!(
        matches!(
            r.answer(&host, na),
            Ok(Reply::Fetched {
                file_bytes: Some(40_000),
                ..
            })
        ),
        "A is whole"
    );
    release_tx.send(()).unwrap();
    assert_eq!(r.answer(&host, nb), Err(HostError::TooLarge));
    let total: u64 = std::fs::read_dir(r.data_dir(A))
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    assert_eq!(total, 40_000, "only a.bin is left");
}

#[test]
fn a_plugin_removed_and_installed_again_is_not_answered_for_the_old_one() {
    let (half_tx, half_rx) = channel::<()>();
    let (go_tx, go_rx) = channel::<()>();
    let half_tx = Mutex::new(half_tx);
    let go_rx = Mutex::new(go_rx);
    let h: Handler = Arc::new(move |_, w| {
        let _ =
            w.write_all(b"HTTP/1.1 200 X\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n");
        let _ = w.write_all(&[9u8; 30_000]);
        let _ = w.flush();
        half_tx.lock().unwrap().send(()).unwrap();
        let _ = go_rx.lock().unwrap().recv_timeout(WAIT);
        let _ = w.write_all(&[9u8; 70_000]);
        let _ = w.flush();
    });
    let s = Server::https(&[HOST], h);
    let mut sp = spec(A);
    sp.perms = &[Permission::Network, Permission::Files];
    let r = Rig::new(&[sp], &s.cert_der, true);
    let host = r.up(&[A], &[]);
    let rx = r.engine.subscribe();
    // A download and a file picker, both open.
    let _ = r.send(&host, A, Request::Fetch(to_file(&url(&s, "/"), "map.bin")));
    half_rx.recv_timeout(WAIT).unwrap();
    let _ = r.send(
        &host,
        A,
        Request::PickFile {
            title: "Pick".into(),
            extensions: vec![],
        },
    );
    let mut pick_req = None;
    let end = Instant::now() + WAIT;
    while pick_req.is_none() && Instant::now() < end {
        if let Ok(EngineEvent::Plugins(PluginEvent::PickFile { req, .. })) =
            rx.recv_timeout(Duration::from_millis(50))
        {
            pick_req = Some(req);
        }
    }
    let pick_req = pick_req.expect("the app is asked");
    // Removed, and the same id installed again at once.
    r.engine.plugin_remove(A).unwrap();
    r.engine.plugins_barrier();
    {
        let data = r.dir.path().join("data");
        let mut sp = spec(A);
        sp.perms = &[Permission::Network, Permission::Files];
        let store = PluginStore::open(&data).unwrap();
        store.upsert(&installed(&sp)).unwrap();
        let folder = data.join("plugins").join(A);
        std::fs::create_dir_all(folder.join("data")).unwrap();
        std::fs::write(folder.join("plugin.toml"), manifest(&sp)).unwrap();
    }
    r.engine.plugin_set_on(A, true).unwrap();
    let Some(ToHost::Load { plugin, .. }) =
        host.wait_for(WAIT, |m| matches!(m, ToHost::Load { .. }))
    else {
        panic!("the new install is loaded")
    };
    host.send(&FromHost::Loaded {
        plugin,
        offers: offers(&[]),
        compiled: None,
    });
    wait_until("running again", || r.state(A) == Some(PluginState::Running));
    // The old download goes on and the old picker is answered: neither
    // reaches the new install.
    go_tx.send(()).unwrap();
    let picked = r.dir.path().join("picked.txt");
    std::fs::write(&picked, b"x").unwrap();
    r.engine.plugin_file_picked(pick_req, Some(picked));
    wait_until("the old download ended", || {
        r.engine.plugin_fetch_counts(A) == (0, 0)
    });
    r.engine.plugins_barrier();
    // Before the new install was loaded, an answer to the old run is fine
    // (the store row is gone a moment before the run ends, and a request
    // that sees that says "not allowed" to the old instance). After it, none
    // may reach the new one.
    let seen = Mutex::new((0usize, Vec::new()));
    host.count(|m| {
        let mut g = seen.lock().unwrap();
        match m {
            ToHost::Load { .. } => g.0 += 1,
            ToHost::Reply { req, result } if g.0 >= 2 => {
                g.1.push(format!("{}: {result:?}", req.0));
            }
            _ => {}
        }
        false
    });
    let (loads, late) = seen.into_inner().unwrap();
    assert_eq!(loads, 2, "the old and the new install were loaded");
    assert!(late.is_empty(), "answers reached the new install: {late:?}");
    let new_files: Vec<_> = std::fs::read_dir(r.data_dir(A)).unwrap().collect();
    assert!(new_files.is_empty(), "no file in the new install");
}

#[test]
fn a_reply_that_stops_coming_ends_after_the_idle_time() {
    let (stuck_tx, stuck_rx) = channel::<()>();
    let (go_tx, go_rx) = channel::<()>();
    let stuck_tx = Mutex::new(stuck_tx);
    let go_rx = Mutex::new(go_rx);
    let h: Handler = Arc::new(move |req, w| {
        if req.path == "/ok" {
            respond(w, 200, &[], b"fine");
            return;
        }
        let _ =
            w.write_all(b"HTTP/1.1 200 X\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n");
        let _ = w.write_all(&[9u8; 1000]);
        let _ = w.flush();
        let _ = stuck_tx.lock().unwrap().send(());
        let _ = go_rx.lock().unwrap().recv_timeout(WAIT);
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::build(&[spec(A)], &s.cert_der, true, |n| {
        n.idle_timeout = Some(Duration::from_millis(300));
    });
    let host = r.up(&[A], &[]);
    // To a file.
    let res = r.ask(
        &host,
        A,
        Request::Fetch(to_file(&url(&s, "/stall"), "map.bin")),
    );
    assert!(matches!(res, Err(HostError::TimedOut)), "{res:?}");
    stuck_rx.recv_timeout(WAIT).unwrap();
    assert_eq!(std::fs::read_dir(r.data_dir(A)).unwrap().count(), 0);
    wait_until("the slot is free", || {
        r.engine.plugin_fetch_counts(A) == (0, 0)
    });
    // In memory.
    let res = r.fetch(&host, A, &url(&s, "/stall"));
    assert!(matches!(res, Err(HostError::TimedOut)), "{res:?}");
    wait_until("the slot is free again", || {
        r.engine.plugin_fetch_counts(A) == (0, 0)
    });
    // And the plugin is as it was.
    assert!(r.fetch(&host, A, &url(&s, "/ok")).is_ok());
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert_eq!(r.strikes(A), 0);
    let _ = go_tx.send(());
}

/// A server that sends `chunks` pieces of 100 bytes, `gap` apart, so a
/// reply takes about `chunks * gap` and never goes quiet for long.
fn trickle(chunks: usize, gap: Duration) -> Handler {
    Arc::new(move |_req, w| {
        let _ = w.write_all(
            format!(
                "HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                chunks * 100
            )
            .as_bytes(),
        );
        for _ in 0..chunks {
            if w.write_all(&[7u8; 100]).and_then(|_| w.flush()).is_err() {
                return;
            }
            std::thread::sleep(gap);
        }
    })
}

#[test]
fn the_limits_are_those_of_the_spec() {
    use dhruva_engine::plugins::net::{FILE_TIMEOUT, IDLE_TIMEOUT, MEMORY_TIMEOUT};
    assert_eq!(IDLE_TIMEOUT, Duration::from_secs(30));
    assert_eq!(FILE_TIMEOUT, Duration::from_secs(60 * 60));
    assert_eq!(MEMORY_TIMEOUT, Duration::from_secs(2 * 60));
}

#[test]
fn slow_download_continues_past_ten_minutes() {
    // The standard limits divided by 1800: 2 minutes in memory is 67 ms,
    // the old 10 minutes for a file would be 333 ms, the new 60 minutes
    // is 2 s. A reply that takes about 800 ms (never quiet for long) ends
    // in memory, and in a file goes on past the old limit to the end.
    let s = Server::https(&[HOST], trickle(8, Duration::from_millis(100)));
    let r = Rig::build(&[spec(A)], &s.cert_der, true, |n| {
        n.limit_divisor = Some(1800);
        n.idle_timeout = Some(Duration::from_secs(5));
    });
    let host = r.up(&[A], &[]);
    let res = r.fetch(&host, A, &url(&s, "/slow"));
    assert!(matches!(res, Err(HostError::TimedOut)), "{res:?}");
    let res = r.ask(
        &host,
        A,
        Request::Fetch(to_file(&url(&s, "/slow"), "map.bin")),
    );
    assert!(res.is_ok(), "{res:?}");
    assert_eq!(
        std::fs::metadata(r.data_dir(A).join("map.bin"))
            .unwrap()
            .len(),
        800
    );
}

#[test]
fn download_ends_at_sixty_minutes() {
    // Bytes keep coming (so the idle rule never fires) but the whole takes
    // 3 s, longer than 60 minutes divided by 1800 (2 s).
    let s = Server::https(&[HOST], trickle(60, Duration::from_millis(50)));
    let r = Rig::build(&[spec(A)], &s.cert_der, true, |n| {
        n.limit_divisor = Some(1800);
        n.idle_timeout = Some(Duration::from_secs(5));
    });
    let host = r.up(&[A], &[]);
    let res = r.ask(
        &host,
        A,
        Request::Fetch(to_file(&url(&s, "/long"), "map.bin")),
    );
    assert!(matches!(res, Err(HostError::TimedOut)), "{res:?}");
    // The partial file is gone and the slot is free.
    assert_eq!(std::fs::read_dir(r.data_dir(A)).unwrap().count(), 0);
    wait_until("the slot is free", || {
        r.engine.plugin_fetch_counts(A) == (0, 0)
    });
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn stall_still_ends_after_30_s() {
    // With the long file limit in force, a download that goes quiet is
    // ended by the idle rule (30 s in the app, 300 ms here), not held for
    // the hour.
    let (go_tx, go_rx) = channel::<()>();
    let go_rx = Mutex::new(go_rx);
    let h: Handler = Arc::new(move |_req, w| {
        let _ =
            w.write_all(b"HTTP/1.1 200 X\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n");
        let _ = w.write_all(&[9u8; 1000]);
        let _ = w.flush();
        let _ = go_rx.lock().unwrap().recv_timeout(WAIT);
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::build(&[spec(A)], &s.cert_der, true, |n| {
        n.idle_timeout = Some(Duration::from_millis(300));
    });
    let host = r.up(&[A], &[]);
    let res = r.ask(
        &host,
        A,
        Request::Fetch(to_file(&url(&s, "/stall"), "map.bin")),
    );
    assert!(matches!(res, Err(HostError::TimedOut)), "{res:?}");
    assert_eq!(std::fs::read_dir(r.data_dir(A)).unwrap().count(), 0);
    let _ = go_tx.send(());
}

#[test]
fn one_deadline_spans_all_the_redirects() {
    // Each step takes 250 ms; the whole is allowed 400 ms. Every step on its
    // own is in time.
    let h: Handler = Arc::new(|req, w| {
        std::thread::sleep(Duration::from_millis(250));
        match req.path.as_str() {
            "/1" => respond(w, 302, &[("Location", "/2")], b""),
            "/2" => respond(w, 302, &[("Location", "/3")], b""),
            _ => respond(w, 200, &[], b"end"),
        }
    });
    let s = Server::https(&[HOST], h);
    let r = Rig::build(&[spec(A)], &s.cert_der, true, |n| {
        n.total_timeout = Some(Duration::from_millis(400));
        n.idle_timeout = Some(Duration::from_millis(350));
    });
    let host = r.up(&[A], &[]);
    let res = r.fetch(&host, A, &url(&s, "/1"));
    assert!(matches!(res, Err(HostError::TimedOut)), "{res:?}");
    // Without the chain, in time.
    assert!(r.fetch(&host, A, &url(&s, "/3")).is_ok());
}

// ---------------------------------------------------------------- the real host

/// A plugin file the engine serves from memory: `spin-job` is real.
struct WasmCode(Vec<u8>);

impl PluginCode for WasmCode {
    fn wasm(&self, _id: &str) -> std::io::Result<Vec<u8>> {
        Ok(self.0.clone())
    }
}

/// An engine with the real plugin host (in this process) and the real
/// `spin-job` test plugin.
fn spin_job_engine() -> (TempDir, Engine) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/plugins/spin-job.wasm");
    let wasm = std::fs::read(&path).unwrap_or_else(|_| {
        panic!("build the test plugins first: scripts/build-plugins.sh ({path:?})")
    });
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    PluginStore::open(&data)
        .unwrap()
        .upsert(&installed(&Spec {
            perms: &[],
            hosts: vec![],
            ..spec(A)
        }))
        .unwrap();
    let mut cfg = common::config(dir.path(), &FakeClock::new());
    cfg.plugin_launcher = Some(Arc::new(dhruva_engine::plugins::InProcessLauncher::new()));
    cfg.plugin_hooks = PluginHooks {
        code: Some(Arc::new(WasmCode(wasm))),
        ..Default::default()
    };
    (dir, common::open(cfg))
}

fn strikes_of(dir: &TempDir, id: &str) -> usize {
    PluginStore::open(&dir.path().join("data"))
        .unwrap()
        .strikes(id)
        .len()
}

/// The first compile of a component takes a while in a debug build.
fn wait_state(e: &Engine, want: impl Fn(&PluginState) -> bool, what: &str) {
    let end = Instant::now() + Duration::from_secs(180);
    loop {
        let st = e
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == A)
            .map(|(_, s)| s);
        if st.as_ref().is_some_and(&want) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}: {st:?}");
        std::thread::yield_now();
    }
}

/// Start the `spin` job and cancel it, until the plugin, which ignores the
/// flag, is trapped by the host. The cancel is its own message and can
/// overtake the start of the job in the host (then it finds nothing to
/// cancel), and a start is dropped while a call is still running: so both
/// are sent again every 200 ms until the plugin is stopped.
fn cancel_until_trapped(e: &Engine, job: u64) {
    let end = Instant::now() + Duration::from_secs(180);
    let mut last = None::<Instant>;
    loop {
        let stopped = e
            .plugin_states()
            .into_iter()
            .any(|(i, s)| i == A && matches!(s, PluginState::Stopped { .. }));
        if stopped {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for the trap");
        if last.is_none_or(|t| t.elapsed() >= Duration::from_millis(200)) {
            e.plugin_test_start_job(A, job, "spin");
            e.plugin_cancel_job(A, job);
            last = Some(Instant::now());
        }
        std::thread::yield_now();
    }
}

// ------------------------------- storage, the whole chain (real guest, real host)

/// An engine with the real host (in this process) and the real
/// `storage-ops` test plugin, whose quota is `quota` bytes. What the plugin
/// logs is collected.
fn storage_ops_engine(
    quota: u64,
    hook: Option<StorageHook>,
) -> (TempDir, Engine, Arc<Mutex<Vec<String>>>) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/plugins/storage-ops.wasm");
    let wasm = std::fs::read(&path).unwrap_or_else(|_| {
        panic!("build the test plugins first: scripts/build-plugins.sh ({path:?})")
    });
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    PluginStore::open(&data)
        .unwrap()
        .upsert(&installed(&Spec {
            perms: &[],
            hosts: vec![],
            storage_bytes: quota,
            ..spec(A)
        }))
        .unwrap();
    let mut cfg = common::config(dir.path(), &FakeClock::new());
    cfg.plugin_launcher = Some(Arc::new(dhruva_engine::plugins::InProcessLauncher::new()));
    cfg.plugin_hooks = PluginHooks {
        code: Some(Arc::new(WasmCode(wasm))),
        storage_hook: hook,
        ..Default::default()
    };
    let e = common::open(cfg);
    let logs = Arc::new(Mutex::new(Vec::new()));
    let sink = logs.clone();
    e.plugin_set_log_sink(Arc::new(move |l: &str| {
        sink.lock().unwrap().push(l.to_string())
    }));
    (dir, e, logs)
}

/// Run the job `name` of `storage-ops` and give back the lines it logged
/// (`<step> <result>`, without the `end` line). The first compile of the
/// component takes a while in a debug build.
fn run_script(e: &Engine, logs: &Mutex<Vec<String>>, name: &str) -> Vec<String> {
    wait_state(e, |s| *s == PluginState::Running, "running");
    let mark = format!("script {name} ");
    let end = Instant::now() + Duration::from_secs(180);
    let mut last = None::<Instant>;
    loop {
        let lines: Vec<String> = logs
            .lock()
            .unwrap()
            .iter()
            .filter_map(|l| l.split_once(&mark).map(|(_, r)| r.to_string()))
            .collect();
        if lines.iter().any(|l| l.starts_with("end")) {
            return lines
                .into_iter()
                .filter(|l| !l.starts_with("end"))
                .collect();
        }
        assert!(Instant::now() < end, "the job never ended: {lines:?}");
        // Sent again until it has begun: a start is dropped while a call runs.
        if lines.is_empty() && last.is_none_or(|t| t.elapsed() >= Duration::from_millis(300)) {
            e.plugin_test_start_job(A, 1, name);
            last = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn plugin_data(dir: &TempDir) -> std::path::PathBuf {
    dir.path().join("data").join("plugins").join(A).join("data")
}

#[test]
fn names_that_escape_reach_the_real_guest_as_invalid_input_and_make_nothing() {
    let (dir, e, logs) = storage_ops_engine(1 << 20, None);
    let lines = run_script(&e, &logs, "escapes");
    assert_eq!(lines.len(), 8, "{lines:?}");
    for l in &lines {
        assert!(l.contains("InvalidInput"), "{l}");
    }
    // Nothing was made, in the folder or beside it.
    assert_eq!(std::fs::read_dir(plugin_data(&dir)).unwrap().count(), 0);
    let above: Vec<_> = std::fs::read_dir(plugin_data(&dir).parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(!above.iter().any(|n| n == "x" || n == "b"), "{above:?}");
}

#[test]
fn a_write_and_a_read_back_go_through_the_whole_chain() {
    let (dir, e, logs) = storage_ops_engine(1 << 20, None);
    let lines = run_script(&e, &logs, "roundtrip");
    let want = [
        "write ok",
        "size Ok(Some(5))",
        "read Ok([101, 108, 108, 111])",
        "rename ok",
        "list Ok([(\"b.bin\", 5)])",
        "remove ok",
        "size-gone Ok(None)",
    ];
    assert_eq!(lines, want, "{lines:?}");
    assert_eq!(std::fs::read_dir(plugin_data(&dir)).unwrap().count(), 0);
}

#[test]
fn an_over_quota_write_is_no_room_to_the_real_guest_and_writes_nothing_more() {
    let quota = 64 * 1024;
    let (dir, e, logs) = storage_ops_engine(quota, None);
    let lines = run_script(&e, &logs, "over-quota");
    let fill = lines.iter().find(|l| l.starts_with("fill")).unwrap();
    assert!(fill.contains("NoRoom"), "{fill}");
    // What reached the disk fits the quota (bytes and 4 KiB for the file).
    let len = std::fs::metadata(plugin_data(&dir).join("big.bin"))
        .unwrap()
        .len();
    assert!(len > 0 && len + 4096 <= quota, "{len}");
    assert!(fill.contains(&format!("written={len}")), "{fill} vs {len}");
    // What the guest saw afterwards: the file's size, and a small write that
    // no longer fits (the count is at the quota's edge).
    let size = lines.iter().find(|l| l.starts_with("size")).unwrap();
    assert_eq!(size, &format!("size Ok(Some({len}))"));
    let small = lines.iter().find(|l| l.starts_with("small")).unwrap();
    let room_left = quota - (len + 4096);
    if room_left > 4096 {
        assert_eq!(small, "small ok");
    } else {
        assert!(small.contains("NoRoom"), "{small}");
    }
    wait_until("the file workers are idle", || e.plugin_file_pool_idle());
    let on_disk = dhruva_engine::plugins::services::scan_folder(&plugin_data(&dir), 1000, 8).bytes;
    wait_until("the quota count is published", || {
        e.plugin_quota_stored(A).is_some()
    });
    assert_eq!(e.plugin_quota_stored(A), Some(on_disk));
}

#[test]
fn a_full_disk_is_no_room_to_the_real_guest_and_the_count_stays_right() {
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let a = armed.clone();
    let hook: StorageHook = Arc::new(move |_, task, folder| {
        if task == "write"
            && a.swap(false, Ordering::SeqCst)
            && let Some(f) = folder
        {
            f.fail_next_write_full();
        }
    });
    let (dir, e, logs) = storage_ops_engine(1 << 20, Some(hook));
    let lines = run_script(&e, &logs, "disk-full");
    assert!(
        lines[0].starts_with("first err") && lines[0].contains("NoRoom"),
        "{lines:?}"
    );
    assert_eq!(lines[1], "second ok");
    assert_eq!(lines[2], "size Ok(Some(5))");
    assert_eq!(
        std::fs::read(plugin_data(&dir).join("a.bin")).unwrap(),
        b"again"
    );
    wait_until("the file workers are idle", || e.plugin_file_pool_idle());
    let on_disk = dhruva_engine::plugins::services::scan_folder(&plugin_data(&dir), 1000, 8).bytes;
    wait_until("the quota count is published", || {
        e.plugin_quota_stored(A).is_some()
    });
    assert_eq!(e.plugin_quota_stored(A), Some(on_disk));
}

#[test]
fn cancel_job_reaches_a_real_plugin_that_ignores_it() {
    let (dir, e) = spin_job_engine();
    wait_state(&e, |s| *s == PluginState::Running, "running");
    // The plugin ignores the flag; the host traps it 5 s after the cancel
    // and says so: the engine stops the plugin and counts a strike.
    cancel_until_trapped(&e, 1);
    assert_eq!(strikes_of(&dir, A), 1);
}

#[test]
fn turning_off_a_plugin_ends_its_job_and_it_can_start_again() {
    let (dir, e) = spin_job_engine();
    wait_state(&e, |s| *s == PluginState::Running, "running");
    e.plugin_test_start_job(A, 1, "spin");
    e.plugin_set_on(A, false).unwrap();
    wait_state(&e, |s| *s == PluginState::Off, "off");
    // Nothing from the job comes back to blame the plugin, and it starts
    // again: a job left running would hold the host's one job worker.
    e.plugin_set_on(A, true).unwrap();
    wait_state(&e, |s| *s == PluginState::Running, "running again");
    cancel_until_trapped(&e, 2);
    assert_eq!(
        strikes_of(&dir, A),
        1,
        "only the job we cancelled was struck, not the first"
    );
}
