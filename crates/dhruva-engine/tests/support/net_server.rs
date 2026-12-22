// SPDX-License-Identifier: GPL-3.0-or-later
//! A small HTTP and HTTPS server on 127.0.0.1 for the network broker's tests.
//! The certificate is made when the server starts (nothing is committed) and
//! is trusted only by the test's broker settings.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// What the server saw of one request.
#[derive(Debug, Clone)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub type Handler = Arc<dyn Fn(&Req, &mut dyn Write) + Send + Sync>;

pub struct Server {
    pub addr: SocketAddr,
    /// The certificate (DER) a client must trust to speak to it.
    pub cert_der: Vec<u8>,
    pub seen: Arc<Mutex<Vec<Req>>>,
    pub connections: Arc<AtomicUsize>,
}

/// A whole response with a length.
pub fn respond(w: &mut dyn Write, status: u16, headers: &[(&str, &str)], body: &[u8]) {
    let mut h = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        h.push_str(&format!("{k}: {v}\r\n"));
    }
    h.push_str("\r\n");
    let _ = w.write_all(h.as_bytes());
    let _ = w.write_all(body);
    let _ = w.flush();
}

/// Response head with no length: the body runs to the end of the
/// connection.
pub fn respond_head_open(w: &mut dyn Write, status: u16) {
    let _ = w.write_all(format!("HTTP/1.1 {status} X\r\nConnection: close\r\n\r\n").as_bytes());
    let _ = w.flush();
}

fn read_req(s: &mut dyn Read) -> Option<Req> {
    let mut r = BufReader::new(s);
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
    let mut it = line.split_whitespace();
    let method = it.next()?.to_string();
    let path = it.next()?.to_string();
    let mut headers = Vec::new();
    loop {
        let mut l = String::new();
        r.read_line(&mut l).ok()?;
        let l = l.trim_end();
        if l.is_empty() {
            break;
        }
        let (k, v) = l.split_once(':')?;
        headers.push((k.trim().to_string(), v.trim().to_string()));
    }
    let len = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).ok()?;
    Some(Req {
        method,
        path,
        headers,
        body,
    })
}

impl Server {
    /// Serve HTTPS with a fresh self-signed certificate for the given names.
    pub fn https(names: &[&str], handler: Handler) -> Server {
        let ck = rcgen::generate_simple_self_signed(
            names.iter().map(|n| n.to_string()).collect::<Vec<_>>(),
        )
        .unwrap();
        let cert_der = ck.cert.der().to_vec();
        let key =
            rustls::pki_types::PrivateKeyDer::try_from(ck.signing_key.serialize_der()).unwrap();
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![ck.cert.der().clone()], key)
            .unwrap();
        Server::start(cert_der, Some(Arc::new(cfg)), handler)
    }

    pub fn http(handler: Handler) -> Server {
        Server::start(Vec::new(), None, handler)
    }

    fn start(
        cert_der: Vec<u8>,
        tls: Option<Arc<rustls::ServerConfig>>,
        handler: Handler,
    ) -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));
        {
            let (seen, connections) = (seen.clone(), connections.clone());
            std::thread::spawn(move || {
                for c in l.incoming() {
                    let Ok(c) = c else { return };
                    connections.fetch_add(1, Ordering::SeqCst);
                    let (handler, seen, tls) = (handler.clone(), seen.clone(), tls.clone());
                    std::thread::spawn(move || serve(c, tls, handler, seen));
                }
            });
        }
        Server {
            addr,
            cert_der,
            seen,
            connections,
        }
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn requests(&self) -> Vec<Req> {
        self.seen.lock().unwrap().clone()
    }
}

fn serve(
    c: TcpStream,
    tls: Option<Arc<rustls::ServerConfig>>,
    handler: Handler,
    seen: Arc<Mutex<Vec<Req>>>,
) {
    match tls {
        None => {
            let mut c = c;
            let Some(req) = read_req(&mut c.try_clone().unwrap()) else {
                return;
            };
            seen.lock().unwrap().push(req.clone());
            handler(&req, &mut c);
        }
        Some(cfg) => {
            let Ok(conn) = rustls::ServerConnection::new(cfg) else {
                return;
            };
            let mut s = rustls::StreamOwned::new(conn, c);
            let Some(req) = read_req(&mut s) else {
                return;
            };
            seen.lock().unwrap().push(req.clone());
            handler(&req, &mut s);
            s.conn.send_close_notify();
            let _ = s.flush();
        }
    }
}
