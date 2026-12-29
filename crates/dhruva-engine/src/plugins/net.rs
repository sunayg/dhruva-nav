// SPDX-License-Identifier: GPL-3.0-or-later

//! The network broker (spec §10.2).
//!
//! A plugin never touches the network. It asks, and the engine does the
//! request here, on a worker thread (never the supervisor, never the `core`
//! lock): HTTPS to the hosts the manifest lists, and nothing else.
//!
//! - The address of every name is looked up once, **checked**
//!   ([`address_allowed`]), and the connection goes to exactly that address
//!   (our resolver is the only one the HTTP client has), so a DNS answer
//!   that changes between check and connect cannot matter.
//! - HTTPS on port 443 only; there is no plain HTTP at all.
//! - An answer that is the device itself (one of its own addresses, or in
//!   the prefix of one) is refused like the LAN is.
//! - Redirects are followed here, not by the client: at most 5, each one
//!   checked against the host list and the address rule again; a redirect to
//!   `http://` is always refused.
//! - No cookies, no proxy from the environment. Time-outs: 30 s with no
//!   bytes ends a request; one deadline covers the whole of it, redirects
//!   included: 2 minutes for an answer kept in memory, 60 minutes for a
//!   download to a file.
//! - What goes wrong while connecting says only "no internet", "the request
//!   timed out" or "could not connect" to
//!   the plugin; the detail goes to the engine's log.
//! - Reply bodies in memory are capped at [`MEMORY_BODY_MAX`]; bigger things
//!   go to a file in the plugin's folder, counted against its quota.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{self, Read as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs as _};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use dhruva_plugin_protocol::{
    FetchRequest, HostError, HttpMethod, MAX_FETCHED_BODY, MAX_HOST_MSG_BODY, MAX_RESPONSE_HEADERS,
    Permission, Reply,
};
use ureq::http::{self, Uri};

use super::files::{self, Download, Reservation};
use super::package::{HostRule, read_manifest};
use super::perms;
use super::validate::MAX_URL_BYTES;
use super::{Shared, lock};

/// Redirects followed, at most.
pub const MAX_REDIRECTS: u32 = 5;
/// Requests of one plugin that run at once; the rest wait.
pub const PER_PLUGIN_RUNNING: usize = 4;
/// Requests that run at once, all plugins together.
pub const GLOBAL_RUNNING: usize = 16;
/// Requests of one plugin that wait; more are told "busy".
pub const PER_PLUGIN_WAITING: usize = 16;
/// Requests that wait, all plugins together.
pub const GLOBAL_WAITING: usize = 64;
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// No bytes at all for this long ends a request (or a download).
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// What a plugin is told when a connect goes wrong, whatever went wrong.
const COULD_NOT_CONNECT: &str = "could not connect";
/// A full check (the store, the permission) is made this often while
/// bytes flow, in chunks; the cheap ones on every chunk.
const FULL_CHECK_EVERY: u32 = 32;
/// The whole of a request whose answer is kept in memory, redirects
/// included.
pub const MEMORY_TIMEOUT: Duration = Duration::from_secs(120);
/// The whole of a request whose answer goes to a file, redirects included.
///
/// 60 minutes: a big chart or data file on a slow link (a marina's wifi, a
/// phone at the edge of coverage) keeps coming as long as bytes keep
/// coming ([`IDLE_TIMEOUT`] ends one that stalls).
pub const FILE_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// Bytes of reply headers sent to the plugin, names and values together.
pub const REPLY_HEADER_BYTES: usize = 32 * 1024;
/// One reply header may be this long (name and value).
const REPLY_HEADER_ONE: usize = 8 * 1024;
/// Request headers: all together.
pub const REQUEST_HEADER_BYTES: usize = 16 * 1024;
/// The reply message must fit inside [`MAX_HOST_MSG_BODY`] (the size every
/// message to or from a host is held to); the headers, and a little for the
/// envelope, come off it. This is smaller than the 4 MiB of spec §10.2
/// ([`MAX_FETCHED_BODY`]), so it wins: more than this goes to a file.
pub const MEMORY_BODY_MAX: usize = {
    let m = MAX_HOST_MSG_BODY - REPLY_HEADER_BYTES - 1024;
    if m < MAX_FETCHED_BODY {
        m
    } else {
        MAX_FETCHED_BODY
    }
};
const CHUNK: usize = 32 * 1024;
const USER_AGENT: &str = "Dhruva-plugin-broker";

// ---------------------------------------------------------------- addresses

/// May the broker connect to this address? No for everything that is not
/// the public internet: this device, the boat's own network and what only
/// looks like them (IPv4 inside IPv6, NAT64, 6to4, Teredo, ISATAP).
pub fn address_allowed(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => v4_allowed(a),
        IpAddr::V6(a) => v6_allowed(a),
    }
}

fn v4_allowed(a: Ipv4Addr) -> bool {
    let [a0, a1, a2, _] = a.octets();
    !(a0 == 0                                   // 0.0.0.0/8, this network
        || a0 == 10                             // RFC 1918
        || (a0 == 100 && (a1 & 0xc0) == 64)     // 100.64.0.0/10, carrier-grade NAT
        || a0 == 127                            // loopback
        || (a0 == 169 && a1 == 254)             // link-local
        || (a0 == 172 && (a1 & 0xf0) == 16)     // RFC 1918
        || (a0 == 192 && a1 == 0 && a2 == 0)    // 192.0.0.0/24, protocol assignments
        || (a0 == 192 && a1 == 0 && a2 == 2)    // documentation
        || (a0 == 192 && a1 == 88 && a2 == 99)  // 6to4 relay anycast
        || (a0 == 192 && a1 == 168)             // RFC 1918
        || (a0 == 198 && (a1 & 0xfe) == 18)     // benchmarking
        || (a0 == 198 && a1 == 51 && a2 == 100) // documentation
        || (a0 == 203 && a1 == 0 && a2 == 113)  // documentation
        || a0 >= 224) // multicast, reserved, broadcast
}

fn v6_allowed(a: Ipv6Addr) -> bool {
    if let Some(v4) = a.to_ipv4_mapped() {
        return v4_allowed(v4);
    }
    let s = a.segments();
    let v4_of =
        |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    // 64:ff9b::/96, NAT64: the last 32 bits are the IPv4 address reached.
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6].iter().all(|x| *x == 0) {
        return v4_allowed(v4_of(s[6], s[7]));
    }
    // 64:ff9b:1::/48, local-use NAT64: never.
    if s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1 {
        return false;
    }
    // ::/8 holds the unspecified and loopback addresses and the old
    // IPv4-compatible form: none of it is a public host.
    if s[0] & 0xff00 == 0 {
        return false;
    }
    // 100::/64, discard-only.
    if s[0] == 0x100 && s[1] == 0 && s[2] == 0 && s[3] == 0 {
        return false;
    }
    // 2002::/16, 6to4: bits 16 to 48 are the IPv4 address.
    if s[0] == 0x2002 && !v4_allowed(v4_of(s[1], s[2])) {
        return false;
    }
    // 2001::/32, Teredo: the server's IPv4 address in the clear, the
    // client's inverted.
    if s[0] == 0x2001 && s[1] == 0 {
        return v4_allowed(v4_of(s[2], s[3])) && v4_allowed(v4_of(!s[6], !s[7]));
    }
    // 2001:db8::/32 and 3fff::/20, documentation.
    if (s[0] == 0x2001 && s[1] == 0x0db8) || (s[0] == 0x3fff && s[1] & 0xf000 == 0) {
        return false;
    }
    // ISATAP: a 64-bit prefix, then 0000:5efe or 0200:5efe and an IPv4
    // address.
    if (s[4] == 0 || s[4] == 0x0200) && s[5] == 0x5efe && !v4_allowed(v4_of(s[6], s[7])) {
        return false;
    }
    // ::ffff:0:a.b.c.d, SIIT.
    if s[0..4].iter().all(|x| *x == 0) && s[4] == 0xffff && s[5] == 0 {
        return v4_allowed(v4_of(s[6], s[7]));
    }
    !(s[0] & 0xffc0 == 0xfe80      // fe80::/10, link-local
        || s[0] & 0xffc0 == 0xfec0 // fec0::/10, site-local (old)
        || s[0] & 0xfe00 == 0xfc00 // fc00::/7, unique-local
        || s[0] & 0xff00 == 0xff00) // ff00::/8, multicast
}

/// Looks a host name up (the system's, in the engine; a test's, in tests).
pub trait Resolver: Send + Sync {
    fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<IpAddr>>;
}

/// The system's resolver.
pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<IpAddr>> {
        Ok((host, port)
            .to_socket_addrs()?
            .map(|a| a.ip())
            .collect::<Vec<_>>())
    }
}

/// A test's function, called with a download's file name.
pub type ScanHook = Arc<dyn Fn(&str) + Send + Sync>;

/// What tests change about the broker, as the broker reads it. In a build
/// without the `test-hooks` feature nothing can set it: every field keeps
/// its default, which is the real behaviour.
#[derive(Clone, Default)]
pub(crate) struct Knobs {
    pub resolver: Option<Arc<dyn Resolver>>,
    pub allow: Vec<IpAddr>,
    pub roots: Vec<Vec<u8>>,
    pub any_port: bool,
    pub interfaces: Option<Vec<(IpAddr, u8)>>,
    pub idle_timeout: Option<Duration>,
    pub connect_timeout: Option<Duration>,
    pub total_timeout: Option<Duration>,
    pub limit_divisor: Option<u32>,
    pub after_scan: Option<ScanHook>,
}

#[cfg(feature = "test-hooks")]
impl From<NetTest> for Knobs {
    fn from(t: NetTest) -> Self {
        Knobs {
            resolver: t.resolver,
            allow: t.allow,
            roots: t.roots,
            any_port: t.any_port,
            interfaces: t.interfaces,
            idle_timeout: t.idle_timeout,
            connect_timeout: t.connect_timeout,
            total_timeout: t.total_timeout,
            limit_divisor: t.limit_divisor,
            after_scan: t.after_scan,
        }
    }
}

/// What tests change about the broker (`PluginHooks::net`). Compiled only
/// with the `test-hooks` feature; the app and release builds have no such
/// type.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct NetTest {
    pub resolver: Option<Arc<dyn Resolver>>,
    /// Addresses that pass [`address_allowed`] in this test, and only these.
    pub allow: Vec<IpAddr>,
    /// Certificates (DER) the broker trusts instead of the bundled roots.
    pub roots: Vec<Vec<u8>>,
    /// Let any port through (the test server's is random); without this
    /// only 443 passes, as in the app.
    pub any_port: bool,
    /// The device's own addresses and prefix lengths, instead of what the
    /// system says.
    pub interfaces: Option<Vec<(IpAddr, u8)>>,
    /// The time with no bytes at all that ends a request (30 s in the app).
    pub idle_timeout: Option<Duration>,
    pub connect_timeout: Option<Duration>,
    /// The overall time of a request, redirects included, whatever it
    /// does with the answer.
    pub total_timeout: Option<Duration>,
    /// Divide the standard overall limits (2 minutes in memory, 60 minutes
    /// to a file) by this, so a test sees the real ratios in milliseconds.
    /// `total_timeout` wins if both are set.
    pub limit_divisor: Option<u32>,
    /// Called with the file name of a download once the folder has been
    /// measured and before anything is held for it.
    pub after_scan: Option<ScanHook>,
}

/// Is `ip` one of the device's own addresses, or inside the prefix of one
/// (`interfaces` is each address with its prefix length)? A name that
/// answers with one would reach the device itself through its own public
/// address, round the address rule.
pub fn is_device_address(ip: IpAddr, interfaces: &[(IpAddr, u8)]) -> bool {
    fn unmap(a: IpAddr) -> IpAddr {
        match a {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(a, IpAddr::V4),
            v4 => v4,
        }
    }
    let ip = unmap(ip);
    interfaces.iter().any(|&(local, prefix)| {
        // A prefix of 0 would be the whole internet: not a real one.
        if prefix == 0 {
            return false;
        }
        match (ip, unmap(local)) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                let p = u32::from(prefix.min(32));
                let mask = !0u32 << (32 - p);
                u32::from(a) & mask == u32::from(b) & mask
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                let p = u32::from(prefix.min(128));
                let mask = !0u128 << (128 - p);
                u128::from(a) & mask == u128::from(b) & mask
            }
            _ => false,
        }
    })
}

/// The device's own addresses with their prefix lengths, as the system says
/// now (read again for every request).
fn system_interfaces() -> io::Result<Vec<(IpAddr, u8)>> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `list` is filled in by the call and freed below; every pointer
    // read from it is checked for null first and used only before the free.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut out = Vec::new();
    let mut cur = list;
    while !cur.is_null() {
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;
        if ifa.ifa_addr.is_null() {
            continue;
        }
        match i32::from(unsafe { (*ifa.ifa_addr).sa_family }) {
            libc::AF_INET => {
                let a = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                let ip = Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr));
                let prefix = if ifa.ifa_netmask.is_null() {
                    32
                } else {
                    let m = unsafe { &*(ifa.ifa_netmask as *const libc::sockaddr_in) };
                    u32::from_be(m.sin_addr.s_addr).count_ones() as u8
                };
                out.push((IpAddr::V4(ip), prefix));
            }
            libc::AF_INET6 => {
                let a = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in6) };
                let ip = Ipv6Addr::from(a.sin6_addr.s6_addr);
                let prefix = if ifa.ifa_netmask.is_null() {
                    128
                } else {
                    let m = unsafe { &*(ifa.ifa_netmask as *const libc::sockaddr_in6) };
                    u128::from(Ipv6Addr::from(m.sin6_addr.s6_addr)).count_ones() as u8
                };
                out.push((IpAddr::V6(ip), prefix));
            }
            _ => {}
        }
    }
    unsafe { libc::freeifaddrs(list) };
    Ok(out)
}

// ---------------------------------------------------------------- policy

/// Where a plugin may go (its manifest).
#[derive(Debug, Clone, Default)]
pub struct Policy {
    pub hosts: Vec<HostRule>,
    /// Any port (tests only; the app allows 443 and nothing else).
    pub any_port: bool,
}

impl Policy {
    fn host_ok(&self, host: &str) -> bool {
        self.hosts.iter().any(|r| r.matches(host))
    }
}

/// A URL that passed the checks.
struct Target {
    uri: Uri,
    host: String,
}

fn refuse(why: &str) -> HostError {
    eprintln!("dhruva: plugin network: refused: {why}");
    HostError::NotAllowed
}

fn bad(why: &str) -> HostError {
    HostError::InvalidInput(why.to_string())
}

/// A URL a plugin may use: https on port 443, a host the manifest lists, no
/// user name, no address instead of a name. (A redirect goes through the
/// same checks, so one to `http://` is refused as well.)
fn check_url(url: &str, policy: &Policy) -> Result<Target, HostError> {
    if url.len() > MAX_URL_BYTES {
        return Err(bad("the address is too long"));
    }
    let uri: Uri = url.parse().map_err(|_| bad("not a web address"))?;
    match uri.scheme_str() {
        Some("https") => {}
        Some("http") => return Err(refuse("plain http")),
        _ => return Err(bad("not an https address")),
    }
    let Some(auth) = uri.authority() else {
        return Err(bad("no host in the address"));
    };
    if auth.as_str().contains('@') {
        return Err(refuse("a user name in the address"));
    }
    let host = auth.host().to_ascii_lowercase();
    if host.is_empty() || host.starts_with('[') || host.parse::<IpAddr>().is_ok() {
        return Err(refuse("an address instead of a host name"));
    }
    if !policy.host_ok(&host) {
        return Err(refuse(&format!("{host} is not in the plugin's host list")));
    }
    if !policy.any_port && uri.port_u16().is_some_and(|p| p != 443) {
        return Err(refuse("a port other than 443"));
    }
    Ok(Target { uri, host })
}

/// The URL a `Location` header names, from the URL it came from.
fn resolve_location(base: &Uri, loc: &str) -> Option<String> {
    let scheme = base.scheme_str()?;
    let auth = base.authority()?.as_str();
    if loc.starts_with("https://") || loc.starts_with("http://") {
        Some(loc.to_string())
    } else if let Some(rest) = loc.strip_prefix("//") {
        Some(format!("{scheme}://{rest}"))
    } else if loc.starts_with('/') {
        Some(format!("{scheme}://{auth}{loc}"))
    } else if loc.contains("://") {
        None
    } else {
        let path = base.path();
        let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
        let dir = if dir.is_empty() { "/" } else { dir };
        Some(format!("{scheme}://{auth}{dir}{loc}"))
    }
}

// ---------------------------------------------------------------- the pinned resolver

/// The HTTP client's resolver: asks ours once, refuses the whole answer if
/// any address in it is not allowed, and returns only what it checked.
struct Pinned {
    inner: Arc<dyn Resolver>,
    allow: Vec<IpAddr>,
    /// The device's own addresses, in a test; else the system's, read for
    /// each lookup.
    interfaces: Option<Vec<(IpAddr, u8)>>,
    refused: Arc<std::sync::atomic::AtomicBool>,
    no_lookup: Arc<std::sync::atomic::AtomicBool>,
}

impl std::fmt::Debug for Pinned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pinned")
    }
}

impl ureq::unversioned::resolver::Resolver for Pinned {
    fn resolve(
        &self,
        uri: &Uri,
        _config: &ureq::config::Config,
        _timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let host = uri.host().ok_or(ureq::Error::HostNotFound)?;
        let port = uri.port_u16().unwrap_or(443);
        let ips = self.inner.resolve(host, port).map_err(|e| {
            self.no_lookup.store(true, Ordering::SeqCst);
            ureq::Error::Io(e)
        })?;
        if ips.is_empty() {
            self.no_lookup.store(true, Ordering::SeqCst);
            return Err(ureq::Error::HostNotFound);
        }
        let denied = |why: &str| {
            self.refused.store(true, Ordering::SeqCst);
            eprintln!("dhruva: plugin network: refused {host}: {why}");
            ureq::Error::Io(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "address refused",
            ))
        };
        // Read again for every lookup (an address can change at any time).
        // If the list cannot be read nothing can be checked: refuse.
        let local = match &self.interfaces {
            Some(l) => l.clone(),
            None => system_interfaces()
                .map_err(|e| denied(&format!("the device's addresses cannot be read: {e}")))?,
        };
        let mut out = self.empty();
        for ip in ips {
            if is_device_address(ip, &local) {
                return Err(denied("that is the device itself"));
            }
            if !(address_allowed(ip) || self.allow.contains(&ip)) {
                return Err(denied("the address is not for plugins"));
            }
            if out.len() < 16 {
                out.push(SocketAddr::new(ip, port));
            }
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------- one request

/// What a request needs from the engine, besides the request.
pub(crate) struct Ctx {
    pub shared: Arc<Shared>,
    pub plugin: String,
    /// The plugin's folder (`<root>/<id>`), where `plugin.toml` is.
    pub folder: Option<std::path::PathBuf>,
    pub storage_bytes: u64,
    pub quota: Arc<super::services::QuotaCell>,
    /// The plugin's run (`Plug::epoch`) this request belongs to, and its
    /// value when the request was made: if it changed, the plugin was turned
    /// off, reloaded or its host died, and the request stops, unanswered.
    pub epoch: Arc<std::sync::atomic::AtomicU64>,
    pub want: u64,
    /// For a fetch a job started without waiting: set when the job ends,
    /// and the request stops, unanswered.
    pub job_over: Option<Arc<std::sync::atomic::AtomicBool>>,
}

/// Why a request stopped without an answer.
pub(crate) enum Stop {
    /// The plugin is gone (nobody to tell).
    Gone,
    /// Tell the plugin.
    Answer(HostError),
}

impl From<HostError> for Stop {
    fn from(e: HostError) -> Self {
        Stop::Answer(e)
    }
}

impl Ctx {
    /// Checked at the start and again between chunks: still the same run of
    /// the plugin, the master and internet switches on, the permission not
    /// revoked, the disk not nearly full.
    pub fn check(&self) -> Result<(), Stop> {
        self.check_quick()?;
        let Some(store) = &self.shared.store else {
            return Err(Stop::Gone);
        };
        if !store.internet_on() {
            return Err(Stop::Answer(HostError::Unavailable(
                "Plugins may not use the internet".into(),
            )));
        }
        if !perms::allowed(store, &self.plugin, Permission::Network) {
            return Err(Stop::Answer(HostError::NotAllowed));
        }
        Ok(())
    }

    pub fn job_over(&self) -> bool {
        self.job_over
            .as_ref()
            .is_some_and(|f| f.load(Ordering::SeqCst))
    }

    /// The checks that read only flags in memory: still the same run of the
    /// plugin, the engine not closing, the disk not nearly full. Cheap
    /// enough for every chunk; the rest (the store is locked for them) is
    /// [`Ctx::check`].
    fn check_quick(&self) -> Result<(), Stop> {
        if self.shared.closed.load(Ordering::SeqCst)
            || self.epoch.load(Ordering::SeqCst) != self.want
            || self.job_over()
        {
            return Err(Stop::Gone);
        }
        if self.shared.disk_low.load(Ordering::SeqCst) {
            return Err(Stop::Answer(HostError::Unavailable(
                "The disk is nearly full".into(),
            )));
        }
        Ok(())
    }

    fn policy(&self) -> Result<Policy, HostError> {
        let folder = self
            .folder
            .as_ref()
            .ok_or_else(|| HostError::Unavailable("the plugin has no folder".into()))?;
        let bytes = std::fs::read(folder.join(super::code::MANIFEST))
            .map_err(|_| HostError::Unavailable("the manifest cannot be read".into()))?;
        let m = read_manifest(&bytes)
            .map_err(|_| HostError::Unavailable("the manifest cannot be read".into()))?;
        Ok(Policy {
            hosts: m.hosts,
            any_port: self.shared.net_knobs.any_port,
        })
    }

    fn data_dir(&self) -> Option<std::path::PathBuf> {
        self.folder.as_ref().map(|f| f.join("data"))
    }
}

/// The request-side checks that need no network: what `to_file` names, the
/// quota it may use, the shape of the request. Run by the supervisor before
/// a request is queued, and again by the worker.
pub(crate) fn precheck(
    f: &FetchRequest,
    storage_bytes: u64,
    over_quota: bool,
) -> Result<(), HostError> {
    if f.headers.len() > dhruva_plugin_protocol::MAX_REQUEST_HEADERS {
        return Err(HostError::TooLarge);
    }
    let mut total = 0usize;
    for (k, v) in &f.headers {
        total += k.len() + v.len();
        forbidden_header(k)?;
        if k.is_empty() || k.len() > 256 || v.len() > 4096 {
            return Err(bad("a header is too long"));
        }
    }
    if total > REQUEST_HEADER_BYTES {
        return Err(HostError::TooLarge);
    }
    if f.url.len() > MAX_URL_BYTES {
        return Err(bad("the address is too long"));
    }
    if f.method == HttpMethod::Get && !f.body.is_empty() {
        return Err(bad("a GET has no body"));
    }
    if let Some(n) = &f.to_file {
        files::safe_file_name(n).map_err(bad)?;
        // No quota, no folder: nothing to write into.
        if storage_bytes == 0 {
            return Err(HostError::NotAllowed);
        }
        if over_quota {
            return Err(HostError::TooLarge);
        }
    }
    Ok(())
}

/// Headers a plugin may not set: the broker owns them.
fn forbidden_header(name: &str) -> Result<(), HostError> {
    const NO: &[&str] = &[
        "cookie",
        "host",
        "content-length",
        "transfer-encoding",
        "connection",
        "upgrade",
        "te",
        "trailer",
        "expect",
        "proxy-authorization",
        "proxy-connection",
        "keep-alive",
    ];
    if NO.iter().any(|n| name.eq_ignore_ascii_case(n)) {
        return Err(bad("that header cannot be set"));
    }
    Ok(())
}

/// A request that failed before an answer came. The plugin is told only
/// what a person can act on (no internet, a time-out, or neither), so it
/// cannot use the broker to learn much about what is reachable; the detail
/// is for the engine's log.
fn map_error(e: ureq::Error, refused: bool, no_lookup: bool, out_of_time: bool) -> Stop {
    if refused {
        return Stop::Answer(HostError::NotAllowed);
    }
    let silent = match &e {
        ureq::Error::Timeout(_) => true,
        ureq::Error::Io(e) => matches!(
            e.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ),
        _ => false,
    };
    if out_of_time || silent {
        return Stop::Answer(HostError::Unavailable("the request timed out".into()));
    }
    let unreachable = matches!(
        &e,
        ureq::Error::Io(e) if matches!(
            e.kind(),
            io::ErrorKind::NetworkUnreachable | io::ErrorKind::NetworkDown
        )
    );
    if no_lookup || unreachable {
        return Stop::Answer(HostError::Unavailable("no internet".into()));
    }
    if matches!(e, ureq::Error::BodyExceedsLimit(_)) {
        return Stop::Answer(HostError::TooLarge);
    }
    eprintln!("dhruva: plugin network: the connect failed: {e}");
    Stop::Answer(HostError::Failed(COULD_NOT_CONNECT.into()))
}

fn agent(
    test: &Knobs,
    left: Duration,
    refused: Arc<std::sync::atomic::AtomicBool>,
    no_lookup: Arc<std::sync::atomic::AtomicBool>,
) -> Result<ureq::Agent, HostError> {
    // `ring` is chosen on purpose (see Cargo.toml); rustls marks its
    // provider as lacking post-quantum key exchange, which a plugin's HTTPS
    // fetch does not need.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let roots = if test.roots.is_empty() {
        ureq::tls::RootCerts::WebPki
    } else {
        let certs: Vec<_> = test
            .roots
            .iter()
            .map(|d| ureq::tls::Certificate::from_der(d).to_owned())
            .collect();
        ureq::tls::RootCerts::new_with_certs(&certs)
    };
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(provider)
        .root_certs(roots)
        .build();
    let idle = test.idle_timeout.unwrap_or(IDLE_TIMEOUT);
    let config = ureq::config::Config::builder()
        // The answer is looked at here, redirects included.
        .max_redirects(0)
        .http_status_as_error(false)
        // Nothing but https is ever asked for.
        .https_only(true)
        // Never the environment's proxy.
        .proxy(None)
        .tls_config(tls)
        .user_agent(USER_AGENT)
        .timeout_connect(Some(
            test.connect_timeout.unwrap_or(CONNECT_TIMEOUT).min(left),
        ))
        // What is left of the one deadline of the whole request.
        .timeout_global(Some(left))
        // No bytes at all for this long: the request ends.
        .timeout_per_read(Some(idle))
        .build();
    let inner: Arc<dyn Resolver> = test
        .resolver
        .clone()
        .unwrap_or_else(|| Arc::new(SystemResolver));
    let allow = test.allow.clone();
    let interfaces = test.interfaces.clone();
    Ok(ureq::Agent::with_parts(
        config,
        ureq::unversioned::transport::DefaultConnector::default(),
        Pinned {
            inner,
            allow,
            interfaces,
            refused,
            no_lookup,
        },
    ))
}

/// Do one request for a plugin. `Err(Stop::Gone)`: the plugin went away.
pub(crate) fn run(ctx: &Ctx, f: &FetchRequest) -> Result<Reply, Stop> {
    ctx.check()?;
    let used_by_fetch = f.to_file.is_some();
    precheck(f, ctx.storage_bytes, ctx.quota.over())?;
    let policy = ctx.policy()?;
    let mut target = check_url(&f.url, &policy)?;
    let test = &ctx.shared.net_knobs;
    let refused = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let no_lookup = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // One deadline for all of it, redirects included.
    let standard = if used_by_fetch {
        FILE_TIMEOUT
    } else {
        MEMORY_TIMEOUT
    };
    let total = test
        .total_timeout
        .or(test.limit_divisor.map(|d| standard / d.max(1)))
        .unwrap_or(standard);
    let deadline = Instant::now() + total;

    let mut method = f.method;
    let mut body: Option<&[u8]> = (!f.body.is_empty()).then_some(f.body.as_slice());
    let mut headers: Vec<(&str, &str)> = f
        .headers
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let mut redirects = 0;
    loop {
        ctx.check()?;
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(HostError::Unavailable("the request timed out".into()).into());
        }
        let agent = agent(test, left, refused.clone(), no_lookup.clone())?;
        let mut rb = http::Request::builder()
            .method(match method {
                HttpMethod::Get => http::Method::GET,
                HttpMethod::Post => http::Method::POST,
            })
            .uri(target.uri.clone());
        for (k, v) in &headers {
            rb = rb.header(*k, *v);
        }
        let result = match body {
            Some(b) => agent.run(rb.body(b).map_err(|_| bad("a header is not valid"))?),
            None if method == HttpMethod::Post => agent.run(
                rb.body(&b""[..])
                    .map_err(|_| bad("a header is not valid"))?,
            ),
            None => agent.run(rb.body(()).map_err(|_| bad("a header is not valid"))?),
        };
        let mut resp = result.map_err(|e| {
            map_error(
                e,
                refused.load(Ordering::SeqCst),
                no_lookup.load(Ordering::SeqCst),
                Instant::now() >= deadline,
            )
        })?;
        let status = resp.status().as_u16();

        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        {
            redirects += 1;
            if redirects > MAX_REDIRECTS {
                return Err(HostError::Failed("too many redirects".into()).into());
            }
            let next = resolve_location(&target.uri, &loc)
                .ok_or_else(|| HostError::Failed("a redirect to a bad address".into()))?;
            let next_target = check_url(&next, &policy)?;
            if next_target.host != target.host {
                // What was meant for one host is not sent to another.
                headers.retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
            }
            if matches!(status, 301..=303) && method == HttpMethod::Post {
                method = HttpMethod::Get;
                body = None;
                headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
            }
            target = next_target;
            continue;
        }

        let out_headers = reply_headers(resp.headers());
        let len = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        let mut reader = resp.body_mut().as_reader();
        return match &f.to_file {
            Some(name) if (200..300).contains(&status) => {
                download(ctx, name, len, &mut reader, status, out_headers)
            }
            Some(_) => Ok(Reply::Fetched {
                status,
                headers: out_headers,
                body: Vec::new(),
                file_bytes: None,
            }),
            None => {
                if len.is_some_and(|l| l > MEMORY_BODY_MAX as u64) {
                    return Err(HostError::TooLarge.into());
                }
                let mut data = Vec::new();
                let mut buf = vec![0u8; CHUNK];
                let mut ticks = Ticks::default();
                loop {
                    let n = reader.read(&mut buf).map_err(|e| read_error(&e))?;
                    if n == 0 {
                        break;
                    }
                    ticks.check(ctx)?;
                    if data.len() + n > MEMORY_BODY_MAX {
                        return Err(HostError::TooLarge.into());
                    }
                    data.extend_from_slice(&buf[..n]);
                }
                ctx.check()?;
                Ok(Reply::Fetched {
                    status,
                    headers: out_headers,
                    body: data,
                    file_bytes: None,
                })
            }
        };
    }
}

fn read_error(e: &io::Error) -> Stop {
    // The client reports its own time-outs inside an `io::Error`.
    let timed_out = matches!(
        e.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    ) || e
        .get_ref()
        .and_then(|i| i.downcast_ref::<ureq::Error>())
        .is_some_and(|u| matches!(u, ureq::Error::Timeout(_)));
    Stop::Answer(if timed_out {
        HostError::Unavailable("the request timed out".into())
    } else {
        eprintln!("dhruva: plugin network: the reply broke off: {e}");
        HostError::Failed("the reply broke off".into())
    })
}

/// The checks while a body comes in: the quick ones on every chunk, the full
/// ones (which lock the store) on the first and then every
/// [`FULL_CHECK_EVERY`] chunks. A download makes its last full check before
/// it is kept.
#[derive(Default)]
struct Ticks(u32);

impl Ticks {
    fn check(&mut self, ctx: &Ctx) -> Result<(), Stop> {
        let full = self.0.is_multiple_of(FULL_CHECK_EVERY);
        self.0 = self.0.wrapping_add(1);
        if full { ctx.check() } else { ctx.check_quick() }
    }
}

/// Reply headers the plugin may see: not cookies, bounded in number and
/// size.
fn reply_headers(h: &http::HeaderMap) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut total = 0usize;
    for (k, v) in h {
        let name = k.as_str();
        if name.eq_ignore_ascii_case("set-cookie") || name.eq_ignore_ascii_case("set-cookie2") {
            continue;
        }
        let Ok(val) = v.to_str() else { continue };
        let size = name.len() + val.len();
        if size > REPLY_HEADER_ONE
            || total + size > REPLY_HEADER_BYTES
            || out.len() >= MAX_RESPONSE_HEADERS
        {
            continue;
        }
        total += size;
        out.push((name.to_string(), val.to_string()));
    }
    out
}

/// The body goes to `<data>/<name>.part`, then to `<name>`. Stops at what
/// is left of the plugin's quota, and when the plugin, the switches or the
/// disk say stop; the `.part` is gone then.
fn download(
    ctx: &Ctx,
    name: &str,
    len: Option<u64>,
    reader: &mut dyn io::Read,
    status: u16,
    headers: Vec<(String, String)>,
) -> Result<Reply, Stop> {
    // A run that ended while the headers came in does nothing to the folder
    // (of what may be a new install of the same id).
    ctx.check()?;
    let dir = ctx
        .data_dir()
        .ok_or_else(|| HostError::Unavailable("the plugin has no folder".into()))?;
    // Only one download of a name at a time (else one would remove the
    // other's `.part`).
    let _claim = ctx
        .shared
        .fetches
        .claim_name(&ctx.plugin, name)
        .ok_or(HostError::Busy)?;
    // What the folder holds is counted in the quota cell, which writes of
    // the plugin's storage and other downloads keep right. The `.part` files
    // of the plugin's other downloads running now are left out (they count
    // themselves in the cell); any other file, whatever it is called, counts.
    let parts = ctx.shared.fetches.parts_of(&ctx.plugin);
    ctx.quota.ensure_counted(&dir, &parts)?;
    if let Some(hook) = ctx.shared.net_knobs.after_scan.clone() {
        hook(name);
    }
    // A name that is a plain file already is replaced: no new entry.
    let replaces = std::fs::symlink_metadata(dir.join(name)).is_ok_and(|m| m.is_file());
    let res = if replaces {
        Reservation::replacing(ctx.quota.clone(), ctx.storage_bytes)?
    } else {
        Reservation::new(ctx.quota.clone(), ctx.storage_bytes)?
    };
    if len.is_some_and(|l| l > res.left()) {
        return Err(HostError::TooLarge.into());
    }
    let mut dl = Download::create(&dir, name, res)?;
    let mut buf = vec![0u8; CHUNK];
    let mut ticks = Ticks::default();
    loop {
        let n = reader.read(&mut buf).map_err(|e| read_error(&e))?;
        if n == 0 {
            break;
        }
        // Checked after the read (which may have waited) and before the
        // bytes are written.
        ticks.check(ctx)?;
        dl.write(&buf[..n])?;
    }
    ctx.check()?;
    let bytes = dl.commit()?;
    Ok(Reply::Fetched {
        status,
        headers,
        body: Vec::new(),
        file_bytes: Some(bytes),
    })
}

// ---------------------------------------------------------------- the worker pool

type Task = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct PoolState {
    waiting: BTreeMap<String, VecDeque<Task>>,
    waiting_total: usize,
    running: BTreeMap<String, usize>,
    running_total: usize,
    ready: VecDeque<(String, Task)>,
    idle: usize,
    threads: usize,
    closed: bool,
    names: BTreeSet<(String, String)>,
}

/// How many tasks a [`FetchPool`] runs and holds.
#[derive(Debug, Clone, Copy)]
pub struct PoolLimits {
    /// Tasks of one plugin that run at once.
    pub per_plugin_running: usize,
    /// Tasks that run at once, all plugins together (the worker threads).
    pub global_running: usize,
    /// Tasks of one plugin that wait; more are told "busy".
    pub per_plugin_waiting: usize,
    /// Tasks that wait, all plugins together.
    pub global_waiting: usize,
    /// Name of the worker threads.
    pub thread_name: &'static str,
}

impl Default for PoolLimits {
    fn default() -> Self {
        PoolLimits {
            per_plugin_running: PER_PLUGIN_RUNNING,
            global_running: GLOBAL_RUNNING,
            per_plugin_waiting: PER_PLUGIN_WAITING,
            global_waiting: GLOBAL_WAITING,
            thread_name: "dhruva-plugin-net",
        }
    }
}

/// The broker's workers: at most [`PER_PLUGIN_RUNNING`] requests of a plugin
/// and [`GLOBAL_RUNNING`] in all run at once; the others wait their turn,
/// plugins in turn. Nothing here ever blocks the caller. The engine's file
/// pool is another one of these with its own [`PoolLimits`].
pub struct FetchPool {
    st: Mutex<PoolState>,
    cv: Condvar,
    lim: PoolLimits,
}

/// A name being downloaded to; free again when dropped.
pub(crate) struct NameClaim {
    pool: Arc<FetchPool>,
    key: (String, String),
}

impl Drop for NameClaim {
    fn drop(&mut self) {
        lock(&self.pool.st).names.remove(&self.key);
    }
}

impl Default for FetchPool {
    fn default() -> Self {
        FetchPool::with_limits(PoolLimits::default())
    }
}

impl FetchPool {
    pub fn with_limits(lim: PoolLimits) -> FetchPool {
        FetchPool {
            st: Mutex::new(PoolState::default()),
            cv: Condvar::new(),
            lim,
        }
    }

    /// Queue a task for `plugin`. `Busy` if too many of its tasks wait (or
    /// too many wait in all) or the pool is closed. Never waits.
    pub fn submit(self: &Arc<Self>, plugin: &str, task: Task) -> Result<(), HostError> {
        let mut st = lock(&self.st);
        if st.closed {
            return Err(HostError::Unavailable("plugins are stopping".into()));
        }
        let mine = st.waiting.get(plugin).map_or(0, VecDeque::len);
        if mine >= self.lim.per_plugin_waiting || st.waiting_total >= self.lim.global_waiting {
            return Err(HostError::Busy);
        }
        st.waiting
            .entry(plugin.to_string())
            .or_default()
            .push_back(task);
        st.waiting_total += 1;
        self.dispatch(&mut st);
        if st.threads == 0 && !st.ready.is_empty() {
            // No worker could be started: do not keep the task.
            if let Some((p, _)) = st.ready.pop_back() {
                if let Some(n) = st.running.get_mut(&p) {
                    *n = n.saturating_sub(1);
                }
                st.running_total = st.running_total.saturating_sub(1);
            }
            return Err(HostError::Unavailable("cannot start a worker".into()));
        }
        Ok(())
    }

    /// Move waiting tasks to the workers while there is room, plugins in
    /// turn (the plugin that ran least recently first).
    fn dispatch(self: &Arc<Self>, st: &mut PoolState) {
        loop {
            if st.running_total >= self.lim.global_running {
                break;
            }
            // The plugin with the fewest running that has one waiting.
            let pick = st
                .waiting
                .iter()
                .filter(|(p, q)| {
                    !q.is_empty()
                        && st.running.get(*p).copied().unwrap_or(0) < self.lim.per_plugin_running
                })
                .min_by_key(|(p, _)| st.running.get(*p).copied().unwrap_or(0))
                .map(|(p, _)| p.clone());
            let Some(p) = pick else { break };
            let Some(task) = st.waiting.get_mut(&p).and_then(VecDeque::pop_front) else {
                break;
            };
            st.waiting_total -= 1;
            if st.waiting.get(&p).is_some_and(VecDeque::is_empty) {
                st.waiting.remove(&p);
            }
            *st.running.entry(p.clone()).or_insert(0) += 1;
            st.running_total += 1;
            st.ready.push_back((p, task));
        }
        if st.ready.is_empty() {
            return;
        }
        if st.ready.len() > st.idle && st.threads < self.lim.global_running {
            let pool = self.clone();
            let spawned = std::thread::Builder::new()
                .name(self.lim.thread_name.into())
                .spawn(move || pool.worker());
            if spawned.is_ok() {
                st.threads += 1;
            }
        }
        self.cv.notify_one();
    }

    fn worker(self: Arc<Self>) {
        let mut st = lock(&self.st);
        loop {
            if st.closed {
                st.threads -= 1;
                return;
            }
            if let Some((plugin, task)) = st.ready.pop_front() {
                drop(st);
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
                st = lock(&self.st);
                if let Some(n) = st.running.get_mut(&plugin) {
                    *n -= 1;
                    if *n == 0 {
                        st.running.remove(&plugin);
                    }
                }
                st.running_total -= 1;
                self.dispatch(&mut st);
                continue;
            }
            st.idle += 1;
            st = self.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            st.idle -= 1;
        }
    }

    /// Nothing runs and nothing waits. Test hook.
    #[cfg(feature = "test-hooks")]
    pub fn idle(&self) -> bool {
        let st = lock(&self.st);
        st.running_total == 0 && st.waiting_total == 0
    }

    /// (running, waiting) requests of a plugin.
    pub fn counts(&self, plugin: &str) -> (usize, usize) {
        let st = lock(&self.st);
        (
            st.running.get(plugin).copied().unwrap_or(0),
            st.waiting.get(plugin).map_or(0, VecDeque::len),
        )
    }

    /// Stop taking work; idle workers end, running ones end at their next
    /// check (which sees the engine closed).
    pub fn close(&self) {
        let mut st = lock(&self.st);
        st.closed = true;
        st.waiting.clear();
        st.waiting_total = 0;
        st.ready.clear();
        self.cv.notify_all();
    }

    /// The `.part` file names of the downloads of `plugin` running now.
    pub(crate) fn parts_of(&self, plugin: &str) -> Vec<String> {
        lock(&self.st)
            .names
            .iter()
            .filter(|(p, _)| p == plugin)
            .map(|(_, n)| format!("{n}.part"))
            .collect()
    }

    pub(crate) fn claim_name(self: &Arc<Self>, plugin: &str, name: &str) -> Option<NameClaim> {
        let key = (plugin.to_string(), name.to_string());
        if lock(&self.st).names.insert(key.clone()) {
            Some(NameClaim {
                pool: self.clone(),
                key,
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn the_address_rule() {
        for no in [
            "0.0.0.0",
            "0.1.2.3",
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "100.127.255.255",
            "224.0.0.1",
            "255.255.255.255",
            "240.0.0.1",
            "192.0.2.1",
            "198.51.100.1",
            "203.0.113.1",
            "198.18.0.1",
            "::",
            "::1",
            "fe80::1",
            "fc00::1",
            "fd12::1",
            "ff02::1",
            "::ffff:10.0.0.1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.1.1",
            "::ffff:100.64.0.1",
            "64:ff9b::a00:1",
            "64:ff9b::7f00:1",
            "64:ff9b::c0a8:101",
            "64:ff9b:1::1",
            "2002:a00:1::1",
            "2002:c0a8:101::1",
            "2002:7f00:1::",
            "2001:0:a00:1::1",
            "2001:0:808:808:0:0:f5ff:fffe",
            "2001:db8::1",
            "::10.0.0.1",
            "fec0::1",
            "::5efe:10.0.0.1",
            "fe80::5efe:10.0.0.1",
        ] {
            assert!(!address_allowed(ip(no)), "{no} must be refused");
        }
        for yes in [
            "8.8.8.8",
            "1.1.1.1",
            "172.15.0.1",
            "172.32.0.1",
            "100.63.0.1",
            "100.128.0.1",
            "93.184.216.34",
            "2606:4700:4700::1111",
            "2001:4860:4860::8888",
            "64:ff9b::808:808",
            "2002:808:808::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(address_allowed(ip(yes)), "{yes} must pass");
        }
    }

    #[test]
    fn urls() {
        let p = Policy {
            hosts: vec![
                HostRule::Exact("api.example.org".into()),
                HostRule::Wildcard("tiles.example.net".into()),
                HostRule::Exact("plain.example.org".into()),
            ],
            any_port: false,
        };
        assert!(check_url("https://api.example.org/x?y=1", &p).is_ok());
        assert!(check_url("https://a.tiles.example.net/", &p).is_ok());
        assert!(check_url("https://API.example.org:443/", &p).is_ok());
        for no in [
            "http://api.example.org/",
            "http://plain.example.org/",
            "https://other.org/",
            "https://tiles.example.net/",
            "https://u:p@api.example.org/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "ftp://api.example.org/",
            "api.example.org/x",
            "https://api.example.org.evil.org/",
            "https://evil.org/@api.example.org",
            "https://api.example.org:8443/",
            "https://api.example.org:80/",
            "https://api.example.org:22/",
        ] {
            assert!(check_url(no, &p).is_err(), "{no}");
        }
        // Tests may open other ports; nothing else changes.
        let t = Policy {
            any_port: true,
            ..p
        };
        assert!(check_url("https://api.example.org:8443/", &t).is_ok());
        assert!(check_url("http://api.example.org:8080/", &t).is_err());
    }

    #[test]
    fn the_systems_own_addresses_include_loopback() {
        let l = system_interfaces().unwrap();
        assert!(is_device_address("127.0.0.1".parse().unwrap(), &l), "{l:?}");
        assert!(!is_device_address("93.184.216.34".parse().unwrap(), &[]));
    }

    #[test]
    fn locations() {
        let b: Uri = "https://a.example.org/x/y?q=1".parse().unwrap();
        let f = |l| resolve_location(&b, l);
        assert_eq!(f("https://b/z").as_deref(), Some("https://b/z"));
        assert_eq!(f("//b/z").as_deref(), Some("https://b/z"));
        assert_eq!(f("/z").as_deref(), Some("https://a.example.org/z"));
        assert_eq!(f("z").as_deref(), Some("https://a.example.org/x/z"));
        assert_eq!(f("gopher://x"), None);
    }

    #[test]
    fn the_memory_cap_is_the_smaller_of_the_two() {
        const { assert!(MEMORY_BODY_MAX < MAX_FETCHED_BODY) };
        const { assert!(MEMORY_BODY_MAX + REPLY_HEADER_BYTES < MAX_HOST_MSG_BODY) };
    }
}
