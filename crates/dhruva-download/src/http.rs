// SPDX-License-Identifier: GPL-3.0-or-later
//! The only HTTP client in Dhruva: HEAD, ranged reads, and a resumable
//! download that uses `Range` with `If-Range`.
//!
//! Nothing here runs by itself. A caller starts every request after a
//! person tapped something.

use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CHUNK_BYTES: usize = 64 * 1024;
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// Longest a HEAD, a ranged read or a small text fetch may take, from the
/// name lookup to the last body byte. These run while a person waits for
/// an answer, on a thread the app shares with chart drawing, so a server
/// that stalls must not hold that thread for long. The download body has
/// no such bound (it may take hours); a stalled read there ends after
/// `timeout_per_read`. Longer than the name lookup and connect limits
/// together, so a slow lookup or connect still ends as `NoInternet`, not
/// as `NoAnswer`.
pub const QUICK_TIMEOUT: Duration = Duration::from_secs(45);
/// Longest name lookup, and longest connect (with TLS).
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const _: () =
    assert!(QUICK_TIMEOUT.as_secs() > RESOLVE_TIMEOUT.as_secs() + CONNECT_TIMEOUT.as_secs());
/// The same bound for `Client::for_tests`, so a stall test ends soon.
const QUICK_TIMEOUT_TESTS: Duration = Duration::from_secs(3);
/// Longest wait for the next bytes of a download body.
const PER_READ_TIMEOUT: Duration = Duration::from_secs(60);
/// The same for `Client::for_tests`: a stalled body ends soon, but a body
/// held for a few seconds by a test still goes on.
const PER_READ_TIMEOUT_TESTS: Duration = Duration::from_secs(8);

/// A download job as saved between runs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobRecord {
    pub source_id: String,
    pub pack_id: String,
    pub url: String,
    pub length: u64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub done_bytes: u64,
    pub unpacked_bytes: u64,
    pub update_of: Option<String>,
}

/// What a HEAD request told us.
#[derive(Clone, Debug, PartialEq)]
pub struct Remote {
    pub length: u64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("No internet connection.")]
    NoInternet,
    /// The server took the connection but stopped answering until a time
    /// limit ran out. The internet may be fine (#100).
    #[error("The server stopped responding.")]
    NoAnswer,
    #[error("{host} answered with error {status}.")]
    Server { host: String, status: u16 },
    #[error("This pack changed on the server. Starting again.")]
    Changed,
    #[error("Stopped.")]
    Stopped,
    #[error("File error: {0}")]
    Io(#[from] std::io::Error),
    #[error("The server did not answer the way we asked: {0}")]
    BadRange(String),
    #[error("Could not make a secure connection to {0}.")]
    Secure(String),
    #[error("Only https:// addresses are allowed: {0}")]
    NotHttps(String),
    /// The request never reached the server, for a reason that has no
    /// name above (a proxy that refuses, for one). The text is that reason.
    #[error("{0}")]
    Unreachable(String),
}

pub struct Client {
    agent: ureq::Agent,
    allow_local_http: bool,
    /// See [`QUICK_TIMEOUT`].
    quick: Duration,
}

impl Default for Client {
    fn default() -> Self {
        Client::new()
    }
}

impl Client {
    /// Client for real use: https only.
    pub fn new() -> Client {
        Client::build(false)
    }

    /// Like `new`, but also allows `http://127.0.0.1` and `http://localhost`.
    #[doc(hidden)]
    pub fn for_tests() -> Client {
        Client::build(true)
    }

    fn build(allow_local_http: bool) -> Client {
        // ring has no post-quantum groups, hence the deprecation note. ring
        // is chosen on purpose so that neither OpenSSL nor aws-lc is built
        // (ring still compiles some C and assembler through cc).
        #[allow(deprecated)]
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .user_agent(format!(
                "Dhruva/{} (+https://github.com/sunayg/dhruva-nav)",
                env!("CARGO_PKG_VERSION")
            ))
            .http_status_as_error(false)
            .https_only(!allow_local_http)
            .tls_config(tls)
            .timeout_resolve(Some(RESOLVE_TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_per_read(Some(if allow_local_http {
                PER_READ_TIMEOUT_TESTS
            } else {
                PER_READ_TIMEOUT
            }))
            .build()
            .into();
        Client {
            agent,
            allow_local_http,
            quick: if allow_local_http {
                QUICK_TIMEOUT_TESTS
            } else {
                QUICK_TIMEOUT
            },
        }
    }

    /// A GET or HEAD request bounded by [`QUICK_TIMEOUT`] as a whole.
    fn quick(
        &self,
        req: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
    ) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
        req.config().timeout_global(Some(self.quick)).build()
    }

    fn check_url(&self, url: &str) -> Result<(), NetError> {
        let lower = url.to_ascii_lowercase();
        let ok = lower.starts_with("https://")
            || (self.allow_local_http
                && ["http://127.0.0.1", "http://localhost"].iter().any(|p| {
                    lower
                        .strip_prefix(p)
                        .is_some_and(|rest| rest.starts_with(':') || rest.starts_with('/'))
                }));
        if ok {
            Ok(())
        } else {
            Err(NetError::NotHttps(url.to_string()))
        }
    }

    /// Size and validators of the file at `url`.
    pub fn head(&self, url: &str) -> Result<Remote, NetError> {
        self.check_url(url)?;
        let resp = self
            .quick(self.agent.head(url))
            .call()
            .map_err(|e| map_err(url, e))?;
        check_status(url, resp.status().as_u16(), &[200])?;
        let length = header(&resp, "content-length")
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or_else(|| invalid("The server did not say how big the file is."))?;
        Ok(Remote {
            length,
            etag: header(&resp, "etag"),
            last_modified: header(&resp, "last-modified"),
        })
    }

    /// `len` bytes starting at `start`.
    pub fn fetch_range(&self, url: &str, start: u64, len: u64) -> Result<Vec<u8>, NetError> {
        self.check_url(url)?;
        if len == 0 {
            return Ok(Vec::new());
        }
        let resp = self
            .quick(self.agent.get(url))
            .header("Range", format!("bytes={}-{}", start, start + len - 1))
            .call()
            .map_err(|e| map_err(url, e))?;
        let status = resp.status().as_u16();
        if status == 200 {
            return Err(NetError::BadRange(
                "it sent the whole file instead of a part".into(),
            ));
        }
        check_status(url, status, &[206])?;
        let mut out = Vec::new();
        resp.into_body()
            .into_reader()
            .take(len)
            .read_to_end(&mut out)
            .map_err(body_err)?;
        if out.len() as u64 != len {
            return Err(NetError::BadRange(format!(
                "asked for {len} bytes, got {}",
                out.len()
            )));
        }
        Ok(out)
    }

    /// A small text file, at most `max_bytes` long.
    pub fn get_text(&self, url: &str, max_bytes: u64) -> Result<String, NetError> {
        self.check_url(url)?;
        let resp = self
            .quick(self.agent.get(url))
            .call()
            .map_err(|e| map_err(url, e))?;
        check_status(url, resp.status().as_u16(), &[200])?;
        let mut out = Vec::new();
        resp.into_body()
            .into_reader()
            .take(max_bytes + 1)
            .read_to_end(&mut out)
            .map_err(body_err)?;
        if out.len() as u64 > max_bytes {
            return Err(invalid("The answer is bigger than allowed."));
        }
        String::from_utf8(out).map_err(|_| invalid("The answer is not text."))
    }

    /// Download `job.url` into `part`, continuing from `job.done_bytes`.
    ///
    /// `progress(done, total)` runs after the first chunk, then at most
    /// every 250 ms, and once at the end; the part file is synced each
    /// time. `stop` is checked for every 64 KiB. After `Stopped` or
    /// `NoInternet` the part file and `done_bytes` are kept for a resume.
    /// `Changed` means the server file was replaced: the part is emptied
    /// and `done_bytes` is 0.
    pub fn download(
        &self,
        job: &mut JobRecord,
        part: &Path,
        stop: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), NetError> {
        self.check_url(&job.url)?;
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(part)?;
        // The part file must match the record: cut extra bytes, and start
        // again if the file is shorter than the record says.
        let on_disk = file.metadata()?.len();
        if on_disk < job.done_bytes {
            job.done_bytes = 0;
        }
        file.set_len(job.done_bytes)?;
        file.seek(SeekFrom::Start(job.done_bytes))?;
        if job.length > 0 && job.done_bytes >= job.length {
            file.sync_all()?;
            progress(job.done_bytes, job.length);
            return Ok(());
        }

        // If-Range needs a strong validator: a weak ETag (`W/"..."`) never
        // matches there, so Last-Modified is used instead. With a weak
        // ETag and nothing else, a resume would always be refused: start
        // again at once. With no validator at all, Range alone is sent and
        // the Content-Range total is the only check (as before).
        let strong_etag = job.etag.as_ref().filter(|t| !t.starts_with("W/"));
        let validator = strong_etag.or(job.last_modified.as_ref()).cloned();
        let weak_only = job.etag.is_some() && validator.is_none();
        if job.done_bytes > 0 && weak_only {
            job.done_bytes = 0;
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
        }
        let resuming = job.done_bytes > 0;
        let mut req = self.agent.get(&job.url);
        if resuming {
            req = req.header("Range", format!("bytes={}-", job.done_bytes));
            if let Some(v) = validator {
                req = req.header("If-Range", v);
            }
        }
        let resp = req.call().map_err(|e| map_err(&job.url, e))?;
        let status = resp.status().as_u16();
        match status {
            206 if resuming => {
                let ok = parse_content_range(header(&resp, "content-range").as_deref())
                    .is_some_and(|(start, total)| {
                        start == job.done_bytes && (job.length == 0 || total == job.length)
                    });
                if !ok {
                    return restart(&mut file, job);
                }
            }
            416 if resuming => return restart(&mut file, job),
            200 if resuming => {
                // The server ignored Range or If-Range failed: new file.
                return restart(&mut file, job);
            }
            200 => {
                job.etag = header(&resp, "etag");
                job.last_modified = header(&resp, "last-modified");
                if let Some(len) = header(&resp, "content-length").and_then(|v| v.parse().ok()) {
                    job.length = len;
                }
            }
            other => return Err(server_error(&job.url, other)),
        }

        let mut reader = resp.into_body().into_reader();
        let mut buf = vec![0u8; CHUNK_BYTES];
        let mut last_progress: Option<Instant> = None;
        loop {
            if stop.load(Ordering::SeqCst) {
                file.sync_all()?;
                return Err(NetError::Stopped);
            }
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    file.sync_all()?;
                    return Err(body_err(e));
                }
            };
            if job.length > 0 && job.done_bytes + n as u64 > job.length {
                // More than the file we checked (a server that sent no
                // Content-Length): not the same file any more.
                return restart(&mut file, job);
            }
            file.write_all(&buf[..n])?;
            job.done_bytes += n as u64;
            if last_progress.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                file.sync_all()?;
                progress(job.done_bytes, job.length);
                last_progress = Some(Instant::now());
            }
        }
        file.sync_all()?;
        if job.length > 0 && job.done_bytes < job.length {
            // Closed early without an error: treat as a lost connection.
            return Err(NetError::NoInternet);
        }
        progress(job.done_bytes, job.length);
        Ok(())
    }
}

/// Empty the part file and the count: the server file is not the one we had.
fn restart(file: &mut std::fs::File, job: &mut JobRecord) -> Result<(), NetError> {
    file.set_len(0)?;
    file.sync_all()?;
    job.done_bytes = 0;
    Err(NetError::Changed)
}

/// `bytes <start>-<end>/<total>` gives (start, total).
fn parse_content_range(v: Option<&str>) -> Option<(u64, u64)> {
    let rest = v?.trim().strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (start, _end) = range.split_once('-')?;
    Some((start.trim().parse().ok()?, total.trim().parse().ok()?))
}

fn header<B>(resp: &ureq::http::Response<B>, name: &str) -> Option<String> {
    resp.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_string())
}

fn invalid(msg: &str) -> NetError {
    NetError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, msg))
}

fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .to_string()
}

fn server_error(url: &str, status: u16) -> NetError {
    NetError::Server {
        host: host_of(url),
        status,
    }
}

fn check_status(url: &str, status: u16, ok: &[u16]) -> Result<(), NetError> {
    if ok.contains(&status) {
        Ok(())
    } else {
        Err(server_error(url, status))
    }
}

/// A failed read of a response body: a time limit that ran out is
/// `NoAnswer`, anything else a lost connection.
fn body_err(e: std::io::Error) -> NetError {
    match map_err("", ureq::Error::from(e)) {
        NetError::NoAnswer => NetError::NoAnswer,
        _ => NetError::NoInternet,
    }
}

fn map_err(url: &str, e: ureq::Error) -> NetError {
    use ureq::Error as E;
    use ureq::Timeout;
    match e {
        E::RequireHttpsOnly(url) => NetError::NotHttps(url),
        E::Tls(_)
        | E::Pem(_)
        | E::Rustls(_)
        | E::TlsRequired
        | E::BadUri(_)
        | E::Http(_)
        | E::TooManyRedirects
        | E::RedirectFailed => NetError::Secure(host_of(url)),
        // No name lookup or no connection in time: most likely no internet.
        E::Timeout(Timeout::Resolve | Timeout::Connect) => NetError::NoInternet,
        // Connected, then the server stopped answering in time.
        E::Timeout(_) | E::BodyStalled => NetError::NoAnswer,
        E::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => NetError::NoAnswer,
        E::Io(_) | E::HostNotFound | E::ConnectionFailed | E::Protocol(_) => NetError::NoInternet,
        other => NetError::Unreachable(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reason `map_err` does not know is a server not reached, never a
    /// file error.
    #[test]
    fn an_unknown_reason_is_unreachable() {
        let e = map_err(
            "https://example.org/a",
            ureq::Error::ConnectProxyFailed("proxy server responded 403/403".into()),
        );
        assert!(
            matches!(&e, NetError::Unreachable(m) if m.contains("403/403")),
            "{e:?}"
        );
        assert!(!e.to_string().contains("File error"), "{e}");
    }
}
