// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Recorded network replies: what the fake network answers.
//!
//! A JSON file with a list of request → reply pairs (or an object with the
//! list under `"replies"`):
//!
//! ```json
//! [
//!   { "request": { "method": "GET", "url": "https://api.example.org/forecast?lat=60" },
//!     "reply":   { "status": 200,
//!                  "headers": [["content-type", "application/json"]],
//!                  "body": "{\"wind_kn\": 12}" } },
//!   { "request": { "method": "POST", "url": "https://api.example.org/log", "body": "ping" },
//!     "reply":   { "status": 204 } },
//!   { "request": { "method": "GET", "url": "https://api.example.org/down" },
//!     "reply":   { "error": "no route to host" } }
//! ]
//! ```
//!
//! - `method` is `GET` or `POST` (default `GET`). `url` must match exactly.
//! - `body` in the request is optional: if it is there it must match the
//!   plugin's body (as text); if it is not, any body matches.
//! - A reply has `status` (default 200), `headers` (default none) and a
//!   body as `body` (text) or `body_hex` (hex digits, for binary).
//! - A reply with `error` makes the fetch fail with that text (the plugin
//!   sees `host-error::failed`).
//! - Pairs that match one request are used in order; the last one repeats.
//! - A request that no pair matches fails with a message that names it
//!   (`no recorded reply for GET https://…`), and the kit remembers it
//!   ([`Kit::unrecorded_fetches`](crate::Kit::unrecorded_fetches)).

use dhruva_plugin_protocol::{FetchRequest, HostError, HttpMethod, Reply};
use serde_json::Value;
use std::sync::Mutex;

/// `(status, headers, body)`.
type Canned = (u16, Vec<(String, String)>, Vec<u8>);

#[derive(Debug)]
struct Pair {
    method: HttpMethod,
    url: String,
    body: Option<String>,
    reply: Result<Canned, String>,
    used: usize,
}

/// The recorded pairs.
#[derive(Debug, Default)]
pub struct RecordedReplies {
    pairs: Mutex<Vec<Pair>>,
}

fn unhex(s: &str) -> Result<Vec<u8>, String> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if !s.len().is_multiple_of(2) {
        return Err("body_hex has an odd number of digits".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&s[i..i + 2], 16)
                .map_err(|_| "body_hex has a character that is not a hex digit".to_string())
        })
        .collect()
}

pub(crate) fn method_name(m: HttpMethod) -> &'static str {
    match m {
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
    }
}

impl RecordedReplies {
    pub fn none() -> RecordedReplies {
        RecordedReplies::default()
    }

    pub fn parse(text: &str) -> Result<RecordedReplies, String> {
        let root: Value =
            serde_json::from_str(text).map_err(|e| format!("the replies file is not JSON: {e}"))?;
        let list = match &root {
            Value::Array(a) => a,
            Value::Object(o) => o
                .get("replies")
                .and_then(Value::as_array)
                .ok_or("the replies file needs a \"replies\" list")?,
            _ => return Err("the replies file must be a list of pairs".into()),
        };
        let mut pairs = Vec::new();
        for (i, p) in list.iter().enumerate() {
            let what = format!("pair {i}");
            let rq = p
                .get("request")
                .ok_or_else(|| format!("{what}: no \"request\""))?;
            let rp = p
                .get("reply")
                .ok_or_else(|| format!("{what}: no \"reply\""))?;
            let method = match rq.get("method").and_then(Value::as_str).unwrap_or("GET") {
                "GET" => HttpMethod::Get,
                "POST" => HttpMethod::Post,
                m => return Err(format!("{what}: method {m:?} is not GET or POST")),
            };
            let url = rq
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{what}: the request needs a \"url\""))?
                .to_string();
            let body = rq.get("body").and_then(Value::as_str).map(str::to_string);
            let reply = if let Some(e) = rp.get("error") {
                Err(e.as_str().unwrap_or("the request failed").to_string())
            } else {
                let status = rp.get("status").and_then(Value::as_u64).unwrap_or(200);
                let status = u16::try_from(status)
                    .map_err(|_| format!("{what}: status {status} is not a number up to 65535"))?;
                let mut headers = Vec::new();
                if let Some(h) = rp.get("headers").and_then(Value::as_array) {
                    for pair in h {
                        let a = pair.as_array();
                        let (Some(k), Some(v)) = (
                            a.and_then(|a| a.first()).and_then(Value::as_str),
                            a.and_then(|a| a.get(1)).and_then(Value::as_str),
                        ) else {
                            return Err(format!("{what}: a header is [name, value]"));
                        };
                        headers.push((k.to_string(), v.to_string()));
                    }
                }
                let body = match (rp.get("body"), rp.get("body_hex")) {
                    (Some(b), None) => b
                        .as_str()
                        .ok_or_else(|| format!("{what}: body must be text"))?
                        .as_bytes()
                        .to_vec(),
                    (None, Some(h)) => {
                        unhex(h.as_str().unwrap_or("")).map_err(|e| format!("{what}: {e}"))?
                    }
                    (None, None) => Vec::new(),
                    (Some(_), Some(_)) => {
                        return Err(format!("{what}: give body or body_hex, not both"));
                    }
                };
                Ok((status, headers, body))
            };
            pairs.push(Pair {
                method,
                url,
                body,
                reply,
                used: 0,
            });
        }
        Ok(RecordedReplies {
            pairs: Mutex::new(pairs),
        })
    }

    pub fn from_file(path: &std::path::Path) -> Result<RecordedReplies, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        RecordedReplies::parse(&text)
    }

    /// The answer for a request; `Err` with the message when nothing is
    /// recorded for it.
    pub(crate) fn answer(&self, req: &FetchRequest) -> Result<Result<Reply, HostError>, String> {
        let mut pairs = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
        let body_text = String::from_utf8_lossy(&req.body).into_owned();
        let matching: Vec<usize> = (0..pairs.len())
            .filter(|&i| {
                let p = &pairs[i];
                p.method == req.method
                    && p.url == req.url
                    && p.body.as_ref().is_none_or(|b| *b == body_text)
            })
            .collect();
        let Some(&last) = matching.last() else {
            return Err(format!(
                "no recorded reply for {} {}{}",
                method_name(req.method),
                req.url,
                if req.body.is_empty() {
                    String::new()
                } else {
                    format!(
                        " with body {:?}",
                        body_text.chars().take(80).collect::<String>()
                    )
                }
            ));
        };
        let pick = matching
            .iter()
            .copied()
            .find(|&i| pairs[i].used == 0)
            .unwrap_or(last);
        pairs[pick].used += 1;
        Ok(match &pairs[pick].reply {
            Err(text) => Err(HostError::Failed(text.clone())),
            Ok((status, headers, body)) => Ok(Reply::Fetched {
                status: *status,
                headers: headers.clone(),
                body: body.clone(),
                file_bytes: None,
            }),
        })
    }
}
