// SPDX-License-Identifier: GPL-3.0-or-later

//! An AI app's side of the calls over HTTP, byte by byte.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};
use socket2::{Domain, Socket, Type};

use super::{WAIT, request};

/// A connection from the local address `from`.
pub fn connect_from(from: IpAddr, to: SocketAddr) -> io::Result<TcpStream> {
    let socket = Socket::new(Domain::for_address(to), Type::STREAM, None)?;
    socket.bind(&SocketAddr::new(from, 0).into())?;
    socket.connect_timeout(&to.into(), Duration::from_secs(5))?;
    let stream = TcpStream::from(socket);
    stream.set_read_timeout(Some(WAIT))?;
    Ok(stream)
}

/// The head of a call: `headers` come after `Host`.
pub fn head(to: SocketAddr, headers: &[(&str, &str)]) -> String {
    let mut head = format!("POST /mcp HTTP/1.1\r\nHost: {to}\r\n");
    for (name, value) in headers {
        head += &format!("{name}: {value}\r\n");
    }
    head + "\r\n"
}

/// The status and body of one answer. `None`: closed with no answer.
pub fn answer(stream: &mut TcpStream) -> Option<(u16, String)> {
    let mut got = Vec::new();
    let mut buf = [0; 4096];
    loop {
        if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&got[..end]).to_lowercase();
            let length: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .map_or(0, |v| v.trim().parse().unwrap());
            if got.len() >= end + 4 + length {
                let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
                let body = String::from_utf8(got[end + 4..end + 4 + length].to_vec()).unwrap();
                return Some((status, body));
            }
        }
        match stream.read(&mut buf) {
            Ok(0) => return None,
            Ok(n) => got.extend_from_slice(&buf[..n]),
            // Closed with what we sent still unread.
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => return None,
            Err(e) => panic!("no answer and not closed: {e}"),
        }
    }
}

/// Send `message` as one call with `key`, as an app of the newest form does,
/// or with `version` alone for an older one.
pub fn send(
    stream: &mut TcpStream,
    to: SocketAddr,
    key: Option<&str>,
    version: Option<&str>,
    message: &Value,
) -> io::Result<()> {
    let body = message.to_string();
    let length = body.len().to_string();
    let bearer = key.map(|k| format!("Bearer {k}"));
    let mut headers = vec![
        ("Accept", "application/json, text/event-stream"),
        ("Content-Type", "application/json"),
        ("Content-Length", &length),
    ];
    if let Some(bearer) = &bearer {
        headers.push(("Authorization", bearer));
    }
    if let Some(version) = version {
        headers.push(("MCP-Protocol-Version", version));
        if version == "2026-07-28" {
            headers.push(("Mcp-Method", message["method"].as_str().unwrap()));
            if let Some(name) = message["params"]["name"].as_str() {
                headers.push(("Mcp-Name", name));
            }
        }
    }
    stream.write_all((head(to, &headers) + &body).as_bytes())
}

/// The JSON-RPC answer to a 200.
pub fn json_of(answer: Option<(u16, String)>) -> Value {
    let (status, body) = answer.expect("closed with no answer");
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).expect(&body)
}

pub fn list() -> Value {
    request(1, "tools/list", json!({}))
}
