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
use std::io::Write as _;
use std::net::IpAddr;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::net::{NetTest, Resolver, address_allowed};
use dhruva_engine::plugins::{PluginCode, PluginEvent, PluginHooks, PluginState, PluginTime};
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
    http_hosts: Vec<&'static str>,
    storage_bytes: u64,
}

fn spec(id: &'static str) -> Spec {
    Spec {
        id,
        perms: NET,
        hosts: vec![HOST],
        http_hosts: vec![],
        storage_bytes: 64 << 20,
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
        "id = \"{}\"\nname = \"Net test\"\nversion = \"1.0.0\"\napi = \"0.1.0\"\nauthor = \"A\"\n\
         licence = \"MIT\"\nsource = \"https://example.org/p\"\ndescription = \"A test.\"\n[permissions]\n",
        s.id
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
        m.push_str(&format!(
            "[network]\nhosts = [{}]\nhttp_hosts = [{}]\n",
            q(&s.hosts),
            q(&s.http_hosts)
        ));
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
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
        cfg.plugin_hooks = PluginHooks {
            time: Some(PluginTime::test()),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            net: Some(NetTest {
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
            }),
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
fn https_to_http_redirect_downgrade_refused() {
    let plain = Server::http(Arc::new(|_, w| respond(w, 200, &[], b"plain")));
    let port = plain.port();
    let h: Handler = Arc::new(move |_, w| {
        let loc = format!("http://{HOST}:{port}/x");
        respond(w, 302, &[("Location", &loc)], b"");
    });
    let s = Server::https(&[HOST], h);
    // A: https only. B: the manifest marks the host for plain http.
    let mut b = spec(B);
    b.http_hosts = vec![HOST];
    let r = Rig::new(&[spec(A), b], &s.cert_der, true);
    let host = r.up(&[A, B], &[]);
    assert_eq!(r.fetch(&host, A, &url(&s, "/")), Err(HostError::NotAllowed));
    assert!(
        plain.requests().is_empty(),
        "the plain server was never asked"
    );
    // Where the manifest allows http for the host, the redirect is followed.
    let (st, body) = body_of(r.fetch(&host, B, &url(&s, "/")));
    assert_eq!((st, body.as_slice()), (200, &b"plain"[..]));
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
fn http_refused_unless_manifest_says_http() {
    let plain = Server::http(Arc::new(|_, w| respond(w, 200, &[], b"plain")));
    let mut b = spec(B);
    b.http_hosts = vec![HOST];
    let r = Rig::new(&[spec(A), b], &[], true);
    let host = r.up(&[A, B], &[]);
    let u = format!("http://{HOST}:{}/", plain.port());
    assert_eq!(r.fetch(&host, A, &u), Err(HostError::NotAllowed));
    assert!(plain.requests().is_empty());
    let (st, body) = body_of(r.fetch(&host, B, &u));
    assert_eq!((st, body.as_slice()), (200, &b"plain"[..]));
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
    r.engine.plugins_barrier();
    // Four run, one waits: the broker's own count, no clocks involved.
    assert_eq!(r.engine.plugin_fetch_counts(A), (4, 1));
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
    // Taking the file away gives the room back.
    std::fs::remove_file(dir.join("one.bin")).unwrap();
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
    assert!(matches!(res, Err(HostError::Unavailable(_))), "{res:?}");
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
    assert!(matches!(res, Err(HostError::Unavailable(_))), "{res:?}");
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
    assert_eq!(r.answer(&host, n), Ok(Reply::File(FdIndex(0))));
    // The handle in the frame: that file, for reading only.
    let fd = host
        .ctl()
        .fds
        .lock()
        .unwrap()
        .pop()
        .expect("a handle came with the reply");
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    assert_eq!(flags & libc::O_ACCMODE, libc::O_RDONLY);
    let mut f = std::fs::File::from(fd);
    let mut text = String::new();
    std::io::Read::read_to_string(&mut f, &mut text).unwrap();
    assert_eq!(text, "the one file");
    assert!(f.write_all(b"x").is_err(), "it cannot be written");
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
                result: Ok(Reply::File(_)),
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
    assert_eq!(r.answer(&host, n), Ok(Reply::File(FdIndex(0))));
    let mut got = host
        .ctl()
        .fds
        .lock()
        .unwrap()
        .pop()
        .map(std::fs::File::from)
        .unwrap();
    let mut t = String::new();
    std::io::Read::read_to_string(&mut got, &mut t).unwrap();
    assert_eq!(t, "abc");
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

#[test]
fn cancel_job_reaches_a_real_plugin_that_ignores_it() {
    let (dir, e) = spin_job_engine();
    wait_state(&e, |s| *s == PluginState::Running, "running");
    e.plugin_test_start_job(A, 1, "spin");
    e.plugin_cancel_job(A, 1);
    // The plugin ignores the flag; the host traps it 5 s after the cancel
    // and says so: the engine stops the plugin and counts a strike.
    wait_state(&e, |s| matches!(s, PluginState::Stopped { .. }), "the trap");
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
    e.plugin_test_start_job(A, 2, "spin");
    e.plugin_cancel_job(A, 2);
    wait_state(
        &e,
        |s| matches!(s, PluginState::Stopped { .. }),
        "the second trap",
    );
    assert_eq!(
        strikes_of(&dir, A),
        1,
        "only the job we cancelled was struck, not the first"
    );
}
