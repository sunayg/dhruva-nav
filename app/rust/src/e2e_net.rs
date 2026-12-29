// SPDX-License-Identifier: GPL-3.0-or-later

//! The stand-in forecast servers of the weather end-to-end test
//! (`app/tool/weather_e2e/`, docs/e2e-weather.md).
//!
//! Compiled only with the `e2e-net` feature, which no build of the app turns
//! on (`scripts/check-test-hooks-absent.sh` checks the default features).
//! With it, a file `e2e-net.json` in the engine's data folder sends the
//! plugins' requests to one address and trusts one certificate there. Without
//! the file the build uses the real servers, as the app does.

use std::io;
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;

use dhruva_engine::plugins::net::{NetTest, Resolver};

/// Every name is the stand-in's address.
struct One(IpAddr);

impl Resolver for One {
    fn resolve(&self, _host: &str, _port: u16) -> io::Result<Vec<IpAddr>> {
        Ok(vec![self.0])
    }
}

/// Reads `{"ip": "10.0.2.2", "root_der_hex": "3082…"}`. `None`: no file, or
/// one that cannot be read (said in the log).
pub(crate) fn from_file(data_dir: &Path) -> Option<NetTest> {
    let text = std::fs::read_to_string(data_dir.join("e2e-net.json")).ok()?;
    let read = parse(&text);
    match &read {
        Some(_) => eprintln!("dhruva: e2e: plugins use the stand-in servers"),
        None => eprintln!("dhruva: e2e: e2e-net.json is not readable"),
    }
    read
}

fn parse(text: &str) -> Option<NetTest> {
    let j: serde_json::Value = serde_json::from_str(text).ok()?;
    let ip: IpAddr = j["ip"].as_str()?.parse().ok()?;
    let hex = j["root_der_hex"].as_str()?;
    let root = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    Some(NetTest {
        resolver: Some(Arc::new(One(ip))),
        allow: vec![ip],
        roots: vec![root],
        // The emulator's host is on the emulator's own network.
        interfaces: Some(Vec::new()),
        ..NetTest::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_address_and_the_certificate() {
        let t = parse(r#"{"ip":"10.0.2.2","root_der_hex":"3082ff"}"#).unwrap();
        assert_eq!(t.allow, ["10.0.2.2".parse::<IpAddr>().unwrap()]);
        assert_eq!(t.roots, [vec![0x30, 0x82, 0xff]]);
        assert!(!t.any_port, "still port 443 only");
    }

    #[test]
    fn a_broken_file_changes_nothing() {
        for bad in [
            "",
            "{}",
            r#"{"ip":"x","root_der_hex":"30"}"#,
            r#"{"ip":"10.0.2.2","root_der_hex":"3"}"#,
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }
}
