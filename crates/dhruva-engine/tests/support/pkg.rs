// SPDX-License-Identifier: GPL-3.0-or-later
//! Build `.dhruvaplugin` files in tests: a zip with a manifest, optionally
//! signed in minisign format with an Ed25519 key.
#![allow(dead_code)]

use std::io::{Cursor, Write};

use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// The 8-byte component header and some filler.
pub fn component(tag: &str) -> Vec<u8> {
    let mut v = b"\0asm\x0d\0\x01\0".to_vec();
    v.extend_from_slice(tag.as_bytes());
    v
}

pub fn sha_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn minisign(sk: &SigningKey, msg: &[u8]) -> (String, String) {
    let b64 = base64::engine::general_purpose::STANDARD;
    let keyid = [1u8, 2, 3, 4, 5, 6, 7, 8];
    let sig = sk.sign(msg).to_bytes();
    let mut line = b"Ed".to_vec();
    line.extend_from_slice(&keyid);
    line.extend_from_slice(&sig);
    let trusted = "timestamp:1 file:plugin.toml";
    let mut g = sig.to_vec();
    g.extend_from_slice(trusted.as_bytes());
    let gsig = sk.sign(&g).to_bytes();
    let minisig = format!(
        "untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {trusted}\n{}\n",
        b64.encode(&line),
        b64.encode(gsig)
    );
    let mut p = b"Ed".to_vec();
    p.extend_from_slice(&keyid);
    p.extend_from_slice(sk.verifying_key().as_bytes());
    let pubf = format!(
        "untrusted comment: minisign public key\n{}\n",
        b64.encode(&p)
    );
    (minisig, pubf)
}

/// A whole package. `extra` is TOML put before `[files]` (permissions,
/// network hosts, ...). `sk` signs it.
pub fn package(
    id: &str,
    version: &str,
    wasm: &[u8],
    extra: &str,
    sk: Option<&SigningKey>,
) -> Vec<u8> {
    package_licensed(id, version, wasm, extra, sk, "MIT")
}

pub fn package_licensed(
    id: &str,
    version: &str,
    wasm: &[u8],
    extra: &str,
    sk: Option<&SigningKey>,
    licence: &str,
) -> Vec<u8> {
    // Two plugins may not share a name.
    let name = match id.rsplit('.').next() {
        Some("rings") | None => "Range rings".to_string(),
        Some(end) => format!("Range rings {end}"),
    };
    package_named(id, &name, version, wasm, extra, sk, licence)
}

pub fn package_named(
    id: &str,
    name: &str,
    version: &str,
    wasm: &[u8],
    extra: &str,
    sk: Option<&SigningKey>,
    licence: &str,
) -> Vec<u8> {
    let m = format!(
        "id = \"{id}\"\nname = \"{name}\"\nversion = \"{version}\"\napi = \"0.2.0\"\n\
         author = \"A. Author\"\nlicence = \"{licence}\"\n\
         source = \"https://example.org/p\"\ndescription = \"A test plugin.\"\n{extra}\n\
         [files]\n\"plugin.wasm\" = \"{}\"\n",
        sha_hex(wasm)
    );
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let o = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut add = |n: &str, d: &[u8]| {
        w.start_file(n, o).unwrap();
        w.write_all(d).unwrap();
    };
    add("plugin.toml", m.as_bytes());
    add("plugin.wasm", wasm);
    if let Some(sk) = sk {
        let (sig, pubf) = minisign(sk, m.as_bytes());
        add("plugin.toml.minisig", sig.as_bytes());
        add("plugin.toml.pub", pubf.as_bytes());
    }
    w.finish().unwrap().into_inner()
}
