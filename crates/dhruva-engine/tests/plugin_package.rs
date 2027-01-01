// SPDX-License-Identifier: GPL-3.0-or-later

//! Package checks and signatures (spec §8.1–§8.3). Fixtures are built here;
//! no binary files are committed.

use std::io::{Cursor, Write};

use base64::Engine as _;
use blake2::{Blake2b512, Digest};
use dhruva_engine::plugins::package::{
    HostRule, PackageError, ProjectKeys, Signature, Trust, host_kind, is_gpl_compatible,
    open_package, trust, verify, verify_with,
};
use dhruva_engine::{HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::Permission;
use ed25519_dalek::{Signer, SigningKey};
use sha2::Sha256;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const COMPONENT: &[u8] = b"\0asm\x0d\0\x01\0 some component bytes";
const CORE_MODULE: &[u8] = b"\0asm\x01\0\0\0 some core module bytes";

fn sha(data: &[u8]) -> String {
    use sha2::Digest as _;
    let d = Sha256::digest(data);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// A manifest listing `files` with their real hashes.
fn manifest(id: &str, name: &str, version: &str, api: &str, files: &[(&str, &[u8])]) -> String {
    manifest_with(id, name, version, api, "MIT", "", files)
}

fn manifest_with(
    id: &str,
    name: &str,
    version: &str,
    api: &str,
    licence: &str,
    extra: &str,
    files: &[(&str, &[u8])],
) -> String {
    let mut s = format!(
        "id = \"{id}\"\nname = \"{name}\"\nversion = \"{version}\"\napi = \"{api}\"\n\
         author = \"A. Author\"\nlicence = \"{licence}\"\n\
         source = \"https://example.org/p\"\ndescription = \"A test plugin.\"\n{extra}\n[files]\n"
    );
    for (n, d) in files {
        s.push_str(&format!("\"{n}\" = \"{}\"\n", sha(d)));
    }
    s
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let o = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (n, d) in entries {
        w.start_file(*n, o).unwrap();
        w.write_all(d).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// A good unsigned package with these ids and versions.
fn good(id: &str, version: &str) -> Vec<u8> {
    let m = manifest(
        id,
        "Range rings",
        version,
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    zip_of(&[("plugin.toml", m.as_bytes()), ("plugin.wasm", COMPONENT)])
}

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

/// minisign files for `msg`: (`.minisig` text, `.pub` text).
fn minisign(sk: &SigningKey, msg: &[u8], prehash: bool) -> (String, String) {
    let b64 = base64::engine::general_purpose::STANDARD;
    let keyid = [1u8, 2, 3, 4, 5, 6, 7, 8];
    let sig = if prehash {
        sk.sign(&Blake2b512::digest(msg)).to_bytes()
    } else {
        sk.sign(msg).to_bytes()
    };
    let mut line = Vec::new();
    line.extend_from_slice(if prehash { b"ED" } else { b"Ed" });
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
    let mut p = Vec::new();
    p.extend_from_slice(b"Ed");
    p.extend_from_slice(&keyid);
    p.extend_from_slice(sk.verifying_key().as_bytes());
    let pubf = format!(
        "untrusted comment: minisign public key\n{}\n",
        b64.encode(&p)
    );
    (minisig, pubf)
}

fn signed(id: &str, version: &str, sk: &SigningKey, prehash: bool) -> Vec<u8> {
    let m = manifest(
        id,
        "Range rings",
        version,
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let (sig, pubf) = minisign(sk, m.as_bytes(), prehash);
    zip_of(&[
        ("plugin.toml", m.as_bytes()),
        ("plugin.wasm", COMPONENT),
        ("plugin.toml.minisig", sig.as_bytes()),
        ("plugin.toml.pub", pubf.as_bytes()),
    ])
}

fn pkg_with_manifest(m: &str) -> Vec<u8> {
    zip_of(&[("plugin.toml", m.as_bytes()), ("plugin.wasm", COMPONENT)])
}

#[test]
fn good_package_opens() {
    let p = open_package(&good("org.example.rings", "1.2.3")).unwrap();
    assert_eq!(p.manifest.id, "org.example.rings");
    assert_eq!(p.manifest.version.to_string(), "1.2.3");
    assert_eq!(p.manifest.api.to_string(), "0.2.0");
    assert_eq!(p.manifest.licence, "MIT");
    assert_eq!(p.manifest.memory_bytes, 128 * 1024 * 1024);
    assert_eq!(p.manifest.storage_bytes, 64 * 1024 * 1024);
    assert_eq!(p.files["plugin.wasm"], COMPONENT);
    assert_eq!(p.manifest.files["plugin.wasm"].len(), 32);
}

#[test]
fn manifest_fields_parse() {
    let extra = "memory_mib = 256\nstorage_mib = 10\n[permissions]\nposition = \"Draws rings\"\nnetwork = \"Gets data\"\n[network]\nhosts = [\"api.example.org\", \"*.noaa.gov\"]\n";
    let m = manifest_with(
        "org.example.w",
        "Wx",
        "1.0.0",
        "0.2.0",
        "MIT",
        extra,
        &[("plugin.wasm", COMPONENT)],
    );
    let p = open_package(&pkg_with_manifest(&m)).unwrap();
    assert_eq!(p.manifest.memory_bytes, 256 * 1024 * 1024);
    assert_eq!(p.manifest.storage_bytes, 10 * 1024 * 1024);
    assert_eq!(
        p.manifest.permissions,
        // sorted by permission name
        vec![
            (Permission::Network, "Gets data".to_string()),
            (Permission::Position, "Draws rings".to_string())
        ]
    );
    assert_eq!(
        p.manifest.hosts,
        vec![
            HostRule::Exact("api.example.org".into()),
            HostRule::Wildcard("noaa.gov".into())
        ]
    );
}

#[test]
fn not_a_zip_is_an_error() {
    assert!(open_package(b"").is_err());
    assert!(open_package(b"PK\x03\x04 garbage garbage garbage").is_err());
    assert!(open_package(&[0xff; 4096]).is_err());
}

#[test]
fn too_many_entries() {
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let mut e: Vec<(String, Vec<u8>)> = vec![
        ("plugin.toml".into(), m.into_bytes()),
        ("plugin.wasm".into(), COMPONENT.to_vec()),
    ];
    for i in 0..63 {
        e.push((format!("f{i}.txt"), vec![1]));
    }
    assert_eq!(e.len(), 65);
    let refs: Vec<(&str, &[u8])> = e.iter().map(|(a, b)| (a.as_str(), b.as_slice())).collect();
    assert_eq!(
        open_package(&zip_of(&refs)).unwrap_err(),
        PackageError::TooManyEntries
    );
}

#[test]
fn too_big_unpacked() {
    // 257 MiB in five listed files; every header is honest.
    let chunk = vec![0u8; 52 * 1024 * 1024];
    let names = ["a.bin", "b.bin", "c.bin", "d.bin", "e.bin"];
    let mut files: Vec<(&str, &[u8])> = vec![("plugin.wasm", COMPONENT)];
    for n in names {
        files.push((n, chunk.as_slice()));
    }
    let m = manifest("org.example.big", "Big", "1.0.0", "0.2.0", &files);
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    w.start_file("plugin.toml", o).unwrap();
    w.write_all(m.as_bytes()).unwrap();
    for (n, d) in &files {
        w.start_file(*n, o).unwrap();
        w.write_all(d).unwrap();
    }
    let z = w.finish().unwrap().into_inner();
    assert_eq!(open_package(&z).unwrap_err(), PackageError::TooBig);
}

#[test]
fn wasm_over_12_mib_is_too_big_with_a_plain_message() {
    let mut wasm = COMPONENT.to_vec();
    wasm.resize(12 * 1024 * 1024 + 1, 0);
    let m = manifest(
        "org.example.big",
        "Big",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", &wasm)],
    );
    let z = zip_of(&[("plugin.toml", m.as_bytes()), ("plugin.wasm", &wasm)]);
    let e = open_package(&z).unwrap_err();
    assert_eq!(e, PackageError::WasmTooBig(13));
    assert_eq!(
        e.to_string(),
        "Plugin code is too big: 13 MiB, limit 12 MiB"
    );
    // Exactly 12 MiB is fine.
    let mut wasm = COMPONENT.to_vec();
    wasm.resize(12 * 1024 * 1024, 0);
    let m = manifest(
        "org.example.big",
        "Big",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", &wasm)],
    );
    let z = zip_of(&[("plugin.toml", m.as_bytes()), ("plugin.wasm", &wasm)]);
    assert!(open_package(&z).is_ok());
}

#[test]
fn lying_header_is_an_error_not_a_panic() {
    // Make the size fields smaller than the data. Whatever the zip reader
    // does, we must get an `Err`, never a panic or a big read.
    let data = vec![7u8; 4096];
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT), ("big.bin", &data)],
    );
    let mut z = zip_of(&[
        ("plugin.toml", m.as_bytes()),
        ("plugin.wasm", COMPONENT),
        ("big.bin", &data),
    ]);
    // 4096 = 00 10 00 00 (le). Patch to 16.
    let needle = [0u8, 0x10, 0, 0];
    let mut hits = 0;
    for i in 0..z.len() - 4 {
        if z[i..i + 4] == needle {
            z[i] = 16;
            z[i + 1] = 0;
            hits += 1;
        }
    }
    assert!(hits >= 2, "patched {hits}");
    assert!(open_package(&z).is_err());
}

#[test]
fn path_escape() {
    for bad in [
        "../x",
        "a/../../x",
        "/etc/passwd",
        "a\\b.txt",
        "C:\\x",
        "./x",
        "a//b",
        "dir/",
    ] {
        let m = manifest(
            "org.example.a",
            "A",
            "1.0.0",
            "0.2.0",
            &[("plugin.wasm", COMPONENT)],
        );
        let z = zip_of(&[
            ("plugin.toml", m.as_bytes()),
            ("plugin.wasm", COMPONENT),
            (bad, b"x"),
        ]);
        match open_package(&z) {
            Err(PackageError::PathEscape(_)) => {}
            other => panic!("{bad:?}: {other:?}"),
        }
    }
}

#[test]
fn path_escape_in_manifest_list() {
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT), ("../x", b"x")],
    );
    assert!(matches!(
        open_package(&pkg_with_manifest(&m)),
        Err(PackageError::PathEscape(_))
    ));
}

#[test]
fn symlink_entry() {
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let o = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    w.start_file("plugin.toml", o).unwrap();
    w.write_all(m.as_bytes()).unwrap();
    w.start_file("plugin.wasm", o).unwrap();
    w.write_all(COMPONENT).unwrap();
    w.add_symlink("link", "/etc/passwd", o).unwrap();
    let z = w.finish().unwrap().into_inner();
    assert_eq!(
        open_package(&z).unwrap_err(),
        PackageError::Link("link".into())
    );
}

#[test]
fn duplicate_entry() {
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let mut z = zip_of(&[
        ("plugin.toml", m.as_bytes()),
        ("plugin.wasm", COMPONENT),
        ("plugin.wasX", COMPONENT),
    ]);
    // Rename the third entry (local and central headers) to the second's name.
    let (a, b) = (b"plugin.wasX", b"plugin.wasm");
    for i in 0..z.len() - a.len() {
        if &z[i..i + a.len()] == a {
            z[i..i + b.len()].copy_from_slice(b);
        }
    }
    match open_package(&z) {
        Err(PackageError::Duplicate(n)) => assert_eq!(n, "plugin.wasm"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn unlisted_file() {
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let z = zip_of(&[
        ("plugin.toml", m.as_bytes()),
        ("plugin.wasm", COMPONENT),
        ("extra.txt", b"hi"),
    ]);
    assert_eq!(
        open_package(&z).unwrap_err(),
        PackageError::Unlisted("extra.txt".into())
    );
}

#[test]
fn listed_file_missing() {
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT), ("data.json", b"{}")],
    );
    assert_eq!(
        open_package(&pkg_with_manifest(&m)).unwrap_err(),
        PackageError::Missing("data.json".into())
    );
}

#[test]
fn wasm_must_be_present_and_listed() {
    let m = manifest("org.example.a", "A", "1.0.0", "0.2.0", &[]);
    assert_eq!(
        open_package(&zip_of(&[
            ("plugin.toml", m.as_bytes()),
            ("plugin.wasm", COMPONENT)
        ]))
        .unwrap_err(),
        PackageError::Unlisted("plugin.wasm".into())
    );
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    assert_eq!(
        open_package(&zip_of(&[("plugin.toml", m.as_bytes())])).unwrap_err(),
        PackageError::Missing("plugin.wasm".into())
    );
    assert!(matches!(
        open_package(&zip_of(&[("plugin.wasm", COMPONENT)])).unwrap_err(),
        PackageError::Missing(_)
    ));
}

#[test]
fn wrong_sha256() {
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let mut other = COMPONENT.to_vec();
    other[10] ^= 1;
    let z = zip_of(&[("plugin.toml", m.as_bytes()), ("plugin.wasm", &other)]);
    assert_eq!(
        open_package(&z).unwrap_err(),
        PackageError::HashMismatch("plugin.wasm".into())
    );
}

/// A package for a reserved id, signed by `sk` (or not signed).
fn reserved_pkg(id: &str, name: &str, sk: Option<&SigningKey>) -> Vec<u8> {
    let m = manifest(id, name, "1.0.0", "0.2.0", &[("plugin.wasm", COMPONENT)]);
    match sk {
        None => pkg_with_manifest(&m),
        Some(sk) => {
            let (sig, pubf) = minisign(sk, m.as_bytes(), false);
            zip_of(&[
                ("plugin.toml", m.as_bytes()),
                ("plugin.wasm", COMPONENT),
                ("plugin.toml.minisig", sig.as_bytes()),
                ("plugin.toml.pub", pubf.as_bytes()),
            ])
        }
    }
}

const KEPT: &str = "This name is kept for Dhruva's own plugins.";

#[test]
fn reserved_id() {
    // Opening a package no longer decides: the signature does (`verify`).
    let z = reserved_pkg("org.dhruva.x", "X", None);
    let p = open_package(&z).unwrap();
    let err = verify(&p).unwrap_err();
    assert_eq!(err, PackageError::ReservedId("org.dhruva.x".into()));
    assert_eq!(err.to_string(), KEPT);
}

#[test]
fn the_project_namespaces_are_all_reserved() {
    // `org.dhruva` itself, and the app's own `org.dhruvanav` namespace, are
    // kept like `org.dhruva.*`. Nearby ids that are not those are free.
    for id in [
        "org.dhruva",
        "org.dhruva.x.y",
        "org.dhruvanav",
        "org.dhruvanav.plugins",
        "org.dhruvanav.dhruva.x",
    ] {
        let z = reserved_pkg(id, "X", None);
        let p = open_package(&z).unwrap();
        assert_eq!(
            verify(&p).unwrap_err(),
            PackageError::ReservedId(id.into()),
            "{id}"
        );
    }
    for id in ["org.dhruvax.y", "org.dhruvanavx.y", "com.dhruva.x"] {
        let z = reserved_pkg(id, "X", None);
        let p = open_package(&z).unwrap();
        assert!(verify(&p).is_ok(), "{id}");
    }
}

#[test]
fn reserved_name() {
    for name in ["Anchor watch", "anchor  WATCH", " Tides "] {
        let z = reserved_pkg("org.example.x", name, None);
        let p = open_package(&z).unwrap();
        assert!(
            matches!(verify(&p), Err(PackageError::ReservedId(_))),
            "{name}"
        );
    }
}

#[test]
fn reserved_id_signed_by_project_key_installs() {
    let project = key(40);
    let keys = ProjectKeys::none().with_key(project.verifying_key().to_bytes(), false);
    for (id, name) in [
        ("org.dhruva.one", "Anchor watch"),
        ("org.dhruva.two", "Tides"),
    ] {
        let z = reserved_pkg(id, name, Some(&project));
        let p = open_package(&z).unwrap();
        assert_eq!(
            verify_with(&p, &keys).unwrap(),
            Signature::Signed {
                key: project.verifying_key().to_bytes()
            },
            "{id}"
        );
    }
}

#[test]
fn reserved_id_other_key_refused() {
    let project = key(40);
    let keys = ProjectKeys::none().with_key(project.verifying_key().to_bytes(), false);
    // Signed by someone else, and not signed at all.
    for sk in [Some(key(41)), None] {
        let z = reserved_pkg("org.dhruva.harbours", "Harbours", sk.as_ref());
        let p = open_package(&z).unwrap();
        let err = verify_with(&p, &keys).unwrap_err();
        assert_eq!(err.to_string(), KEPT);
        assert!(matches!(err, PackageError::ReservedId(_)));
    }
    // The keys the app ships (none yet) let nobody in.
    let z = reserved_pkg("org.dhruva.harbours", "Harbours", Some(&project));
    let p = open_package(&z).unwrap();
    assert!(matches!(verify(&p), Err(PackageError::ReservedId(_))));
}

#[test]
fn reserved_id_revoked_key_refused() {
    let project = key(40);
    let keys = ProjectKeys::none().with_key(project.verifying_key().to_bytes(), true);
    let z = reserved_pkg("org.dhruva.harbours", "Harbours", Some(&project));
    let p = open_package(&z).unwrap();
    let err = verify_with(&p, &keys).unwrap_err();
    assert_eq!(err.to_string(), KEPT, "same copy as any other signer");
    assert!(matches!(err, PackageError::ReservedId(_)));
    // The same key listed twice, once revoked: still refused.
    let keys = ProjectKeys::none()
        .with_key(project.verifying_key().to_bytes(), false)
        .with_key(project.verifying_key().to_bytes(), true);
    assert!(verify_with(&p, &keys).is_err());
}

#[test]
fn project_keys_do_not_change_other_ids() {
    let project = key(40);
    let keys = ProjectKeys::none().with_key(project.verifying_key().to_bytes(), false);
    let z = signed("org.example.x", "1.0.0", &key(3), false);
    let p = open_package(&z).unwrap();
    assert!(matches!(
        verify_with(&p, &keys).unwrap(),
        Signature::Signed { .. }
    ));
    let z = good("org.example.x", "1.0.0");
    assert_eq!(
        verify_with(&open_package(&z).unwrap(), &keys).unwrap(),
        Signature::Unsigned
    );
}

#[test]
fn shipped_project_keys_all_parse() {
    // Every file in assets/plugin-keys must be a minisign public key.
    let k = ProjectKeys::shipped();
    assert_eq!(k.unreadable(), 0);
}

#[test]
fn shipped_project_key_is_active() {
    // The project's signing key (id 765ECF9A6B1CC3FA) ships as an active key.
    let text = include_str!("../assets/plugin-keys/dhruva-plugins.pub");
    let line = text.lines().nth(1).unwrap().trim();
    let raw = base64::engine::general_purpose::STANDARD
        .decode(line)
        .unwrap();
    assert_eq!(raw.len(), 42);
    assert_eq!(&raw[..2], b"Ed");
    let mut id = raw[2..10].to_vec();
    id.reverse();
    assert_eq!(
        id.iter().map(|b| format!("{b:02X}")).collect::<String>(),
        "765ECF9A6B1CC3FA"
    );
    let key: [u8; 32] = raw[10..].try_into().unwrap();
    let k = ProjectKeys::shipped();
    assert!(k.is_active(&key));
    assert!(!k.is_revoked(&key));
}

#[test]
fn api_too_new() {
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "9.0.0",
        &[("plugin.wasm", COMPONENT)],
    );
    assert_eq!(
        open_package(&pkg_with_manifest(&m)).unwrap_err(),
        PackageError::ApiTooNew("9.0.0".parse().unwrap())
    );
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.3.0",
        &[("plugin.wasm", COMPONENT)],
    );
    assert!(matches!(
        open_package(&pkg_with_manifest(&m)),
        Err(PackageError::ApiTooNew(_))
    ));
}

/// Before 1.0 the API still changes, so an earlier minor does not run either.
#[test]
fn api_too_old() {
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.1.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let e = open_package(&pkg_with_manifest(&m)).unwrap_err();
    assert_eq!(e, PackageError::ApiTooOld);
    assert_eq!(
        e.to_string(),
        "This plugin was made for an older Dhruva. Get a newer version of it."
    );
}

/// A package for `api` whose manifest has `extra` after the fixed lines.
fn with_api(api: &str, extra: &str) -> Vec<u8> {
    pkg_with_manifest(&manifest_with(
        "org.example.a",
        "A",
        "1.0.0",
        api,
        "MIT",
        extra,
        &[("plugin.wasm", COMPONENT)],
    ))
}

/// Things a later Dhruva may add to `plugin.toml`.
const FROM_LATER: &[&str] = &[
    "later = \"x\"\n",
    "[appearance]\ncolour = \"red\"\n",
    "[permissions]\nteleport = \"x\"\n",
    "[permissions]\nposition = { why = \"x\", every_s = 5 }\n",
    "[permissions]\nnetwork = \"x\"\n[network]\nhosts = [\"a.example.org\"]\nmax_kib = 1\n",
    "memory_mib = 4096\n",
];

/// The API version is read first: a plugin of another version is not called
/// broken for holding what this build does not know.
#[test]
fn another_api_is_said_before_anything_else_is_judged() {
    for extra in FROM_LATER {
        assert_eq!(
            open_package(&with_api("0.3.0", extra)).unwrap_err(),
            PackageError::ApiTooNew("0.3.0".parse().unwrap()),
            "{extra}"
        );
        assert_eq!(
            open_package(&with_api("0.1.0", extra)).unwrap_err(),
            PackageError::ApiTooOld,
            "{extra}"
        );
    }
}

/// With no readable `api`, the strict read reports the file as before.
#[test]
fn an_unreadable_api_leaves_the_strict_read_to_report() {
    let good = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.3.0",
        &[("plugin.wasm", COMPONENT)],
    );
    for (from, to) in [
        ("api = \"0.3.0\"\n", ""),
        ("api = \"0.3.0\"", "api = 3"),
        ("api = \"0.3.0\"", "api = \"three\""),
        ("api = \"0.3.0\"", "api = \"0.3.0"),
    ] {
        let r = open_package(&pkg_with_manifest(&good.replace(from, to)));
        assert!(
            matches!(r, Err(PackageError::BadManifest(_))),
            "{to:?}: {r:?}"
        );
    }
}

/// A top-level key or table added later is skipped, and grants nothing.
#[test]
fn an_unknown_top_level_key_is_skipped_and_grants_nothing() {
    let base = "memory_mib = 32\n[permissions]\nnetwork = \"x\"\n\
                [network]\nhosts = [\"a.example.org\"]\n";
    let want = open_package(&with_api("0.2.0", base)).unwrap().manifest;
    for extra in [
        format!("later = \"x\"\n{base}"),
        format!("memory_mb = 1000\n{base}"),
        format!("{base}[appearance]\ncolour = \"red\"\n"),
        format!("{base}[more.permissions]\nposition = \"x\"\n[[more.hosts]]\nname = \"b.org\"\n"),
    ] {
        let got = open_package(&with_api("0.2.0", &extra))
            .unwrap_or_else(|e| panic!("{e}: {extra}"))
            .manifest;
        assert_eq!(got, want, "{extra}");
    }
}

/// The icon is a name of 1 to 32 of a-z, 0-9 and '-', a letter first.
#[test]
fn an_icon_name_is_read() {
    let long = "a".repeat(32);
    for name in ["a", "wind", "chart-line", "moon2", "no-such-icon", &long] {
        let extra = format!("icon = \"{name}\"\n");
        let m = open_package(&with_api("0.2.0", &extra)).unwrap().manifest;
        assert_eq!(m.icon.as_deref(), Some(name));
    }
    assert_eq!(
        open_package(&with_api("0.2.0", "")).unwrap().manifest.icon,
        None
    );
}

/// Anything else counts as no icon. It never refuses the package.
#[test]
fn a_bad_icon_counts_as_none() {
    let long = format!("icon = \"{}\"\n", "a".repeat(33));
    for extra in [
        "icon = \"\"\n",
        "icon = \"Wind\"\n",
        "icon = \"2moons\"\n",
        "icon = \"-wind\"\n",
        "icon = \"wind.svg\"\n",
        "icon = \"chart_line\"\n",
        "icon = \"wind \"\n",
        "icon = \"w\\u00efnd\"\n",
        &long,
        "icon = 3\n",
        "icon = true\n",
        "icon = 1979-05-27\n",
        "icon = [\"wind\"]\n",
        "icon = { name = \"wind\" }\n",
        "[icon]\nname = \"wind\"\n",
    ] {
        let m = open_package(&with_api("0.2.0", extra))
            .unwrap_or_else(|e| panic!("{e}: {extra}"))
            .manifest;
        assert_eq!(m.icon, None, "{extra}");
    }
}

/// Inside `[permissions]` and `[network]` nothing is skipped: it could be a
/// limit the author relies on.
#[test]
fn an_unknown_key_in_permissions_or_network_is_refused() {
    for extra in [
        "[permissions]\nteleport = \"x\"\n",
        "[permissions]\nnetwork = \"x\"\n[network]\nhosts = [\"a.example.org\"]\nmax_kib = 1\n",
    ] {
        let r = open_package(&with_api("0.2.0", extra));
        assert!(
            matches!(r, Err(PackageError::BadManifest(_))),
            "{extra}: {r:?}"
        );
    }
}

/// The signature covers the exact bytes, unknown keys included.
#[test]
fn a_signature_covers_an_unknown_key() {
    let sk = key(3);
    let m = manifest_with(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        "MIT",
        "later = \"one\"\n",
        &[("plugin.wasm", COMPONENT)],
    );
    let (sig, pubf) = minisign(&sk, m.as_bytes(), true);
    let pack = |m: &str| {
        zip_of(&[
            ("plugin.toml", m.as_bytes()),
            ("plugin.wasm", COMPONENT),
            ("plugin.toml.minisig", sig.as_bytes()),
            ("plugin.toml.pub", pubf.as_bytes()),
        ])
    };
    assert_eq!(
        verify(&open_package(&pack(&m)).unwrap()),
        Ok(Signature::Signed {
            key: sk.verifying_key().to_bytes()
        })
    );
    let changed = m.replace("later = \"one\"", "later = \"two\"");
    assert_eq!(
        verify(&open_package(&pack(&changed)).unwrap()),
        Err(PackageError::BadSignature)
    );
}

#[test]
fn bad_manifests() {
    let ok = |extra: &str, id: &str, ver: &str, lic: &str| {
        manifest_with(
            id,
            "A",
            ver,
            "0.2.0",
            lic,
            extra,
            &[("plugin.wasm", COMPONENT)],
        )
    };
    let cases = [
        ok("", "Not An Id", "1.0.0", "MIT"),
        ok("", "x", "1.0.0", "MIT"),
        ok("", "org.example.a", "one", "MIT"),
        ok("", "org.example.a", "1.0.0", "MIT AND"),
        ok("", "org.example.a", "1.0.0", ""),
        ok(
            "[permissions]\nteleport = \"x\"\n",
            "org.example.a",
            "1.0.0",
            "MIT",
        ),
        ok(
            "[permissions]\nposition = \"\"\n",
            "org.example.a",
            "1.0.0",
            "MIT",
        ),
        // network host without the network permission, and the reverse
        ok(
            "[network]\nhosts = [\"a.example.org\"]\n",
            "org.example.a",
            "1.0.0",
            "MIT",
        ),
        ok(
            "[permissions]\nnetwork = \"x\"\n",
            "org.example.a",
            "1.0.0",
            "MIT",
        ),
        ok("memory_mib = 0\n", "org.example.a", "1.0.0", "MIT"),
        ok("memory_mib = 2000\n", "org.example.a", "1.0.0", "MIT"),
        ok("storage_mib = 5000\n", "org.example.a", "1.0.0", "MIT"),
        // A limit or permission this build does not know is never skipped.
        ok(
            "[permissions]\nnetwork = \"x\"\n[network]\nhosts = [\"a.example.org\"]\nmax_kib = 1\n",
            "org.example.a",
            "1.0.0",
            "MIT",
        ),
        "this is = not [ toml".to_string(),
        String::new(),
    ];
    for (i, c) in cases.iter().enumerate() {
        match open_package(&pkg_with_manifest(c)) {
            Err(PackageError::BadManifest(_)) => {}
            other => panic!("case {i}: {other:?}\n{c}"),
        }
    }
    // A non-proprietary licence needs a source.
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    )
    .replace("source = \"https://example.org/p\"\n", "");
    assert!(matches!(
        open_package(&pkg_with_manifest(&m)),
        Err(PackageError::BadManifest(_))
    ));
    let m = manifest_with(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        "LicenseRef-Proprietary",
        "",
        &[("plugin.wasm", COMPONENT)],
    )
    .replace("source = \"https://example.org/p\"\n", "");
    assert!(open_package(&pkg_with_manifest(&m)).is_ok());
}

#[test]
fn huge_manifest_is_refused() {
    let mut m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    m.push_str(&"# padding padding padding padding\n".repeat(40_000));
    assert!(m.len() > 1024 * 1024);
    assert!(open_package(&pkg_with_manifest(&m)).is_err());
}

#[test]
fn deep_toml_is_an_error_not_a_stack_overflow() {
    for body in [
        format!("a = {}1{}\n", "[".repeat(100_000), "]".repeat(100_000)),
        format!("a = {}1{}\n", "{ b = ".repeat(50_000), "}".repeat(50_000)),
        format!("[{}]\n", "a.".repeat(50_000) + "a"),
    ] {
        assert!(body.len() < 1024 * 1024);
        assert!(open_package(&pkg_with_manifest(&body)).is_err());
    }
}

#[test]
fn not_a_plugin_wasm() {
    for bad in [
        CORE_MODULE,
        b"not wasm at all".as_slice(),
        b"\0asm".as_slice(),
        b"".as_slice(),
    ] {
        let m = manifest(
            "org.example.a",
            "A",
            "1.0.0",
            "0.2.0",
            &[("plugin.wasm", bad)],
        );
        let z = zip_of(&[("plugin.toml", m.as_bytes()), ("plugin.wasm", bad)]);
        assert_eq!(open_package(&z).unwrap_err(), PackageError::NotAPluginWasm);
    }
}

#[test]
fn signed_package_verifies() {
    for prehash in [true, false] {
        let sk = key(5);
        let p = open_package(&signed("org.example.a", "1.0.0", &sk, prehash)).unwrap();
        assert_eq!(
            verify(&p).unwrap(),
            Signature::Signed {
                key: *sk.verifying_key().as_bytes()
            }
        );
    }
}

#[test]
fn unsigned_package_is_unsigned() {
    let p = open_package(&good("org.example.a", "1.0.0")).unwrap();
    assert_eq!(verify(&p).unwrap(), Signature::Unsigned);
}

#[test]
fn flipped_signature_byte_is_refused() {
    let sk = key(5);
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let b64 = base64::engine::general_purpose::STANDARD;
    let (sig, pubf) = minisign(&sk, m.as_bytes(), true);
    let lines: Vec<&str> = sig.lines().collect();
    // Flip a byte in the signature itself, in the decoded form, and also
    // in the global signature and in the trusted comment.
    let mut raw = b64.decode(lines[1]).unwrap();
    raw[20] ^= 1;
    let s1 = format!(
        "{}\n{}\n{}\n{}\n",
        lines[0],
        b64.encode(&raw),
        lines[2],
        lines[3]
    );
    let mut graw = b64.decode(lines[3]).unwrap();
    graw[3] ^= 1;
    let s2 = format!(
        "{}\n{}\n{}\n{}\n",
        lines[0],
        lines[1],
        lines[2],
        b64.encode(&graw)
    );
    let s3 = format!("{}\n{}\n{}x\n{}\n", lines[0], lines[1], lines[2], lines[3]);
    // A different key's public file.
    let (_, other_pub) = minisign(&key(6), m.as_bytes(), true);
    for (s, p) in [
        (s1, pubf.clone()),
        (s2, pubf.clone()),
        (s3, pubf.clone()),
        (sig.clone(), other_pub),
        ("garbage".to_string(), pubf.clone()),
        (sig.clone(), "garbage".to_string()),
    ] {
        let z = zip_of(&[
            ("plugin.toml", m.as_bytes()),
            ("plugin.wasm", COMPONENT),
            ("plugin.toml.minisig", s.as_bytes()),
            ("plugin.toml.pub", p.as_bytes()),
        ]);
        let pkg = open_package(&z).unwrap();
        assert_eq!(verify(&pkg).unwrap_err(), PackageError::BadSignature);
    }
    // A signature without its public key, and the reverse.
    for entries in [
        vec![("plugin.toml.minisig", sig.as_bytes())],
        vec![("plugin.toml.pub", pubf.as_bytes())],
    ] {
        let mut e = vec![("plugin.toml", m.as_bytes()), ("plugin.wasm", COMPONENT)];
        e.extend(entries);
        let pkg = open_package(&zip_of(&e)).unwrap();
        assert_eq!(verify(&pkg).unwrap_err(), PackageError::BadSignature);
    }
}

#[test]
fn signature_over_another_manifest_is_refused() {
    let sk = key(5);
    let other = manifest(
        "org.example.b",
        "B",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let (sig, pubf) = minisign(&sk, other.as_bytes(), true);
    let m = manifest(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    let z = zip_of(&[
        ("plugin.toml", m.as_bytes()),
        ("plugin.wasm", COMPONENT),
        ("plugin.toml.minisig", sig.as_bytes()),
        ("plugin.toml.pub", pubf.as_bytes()),
    ]);
    let pkg = open_package(&z).unwrap();
    assert_eq!(verify(&pkg).unwrap_err(), PackageError::BadSignature);
}

fn installed(id: &str, version: &str, key: Option<[u8; 32]>) -> InstalledPlugin {
    InstalledPlugin {
        id: id.to_string(),
        version: version.to_string(),
        sha256: [0; 32],
        key,
        source: InstallSource::File,
        on: true,
        granted: vec![],
        revoked: vec![],
        memory_bytes: 1,
        storage_bytes: 1,
        licence: "MIT".into(),
        host: HostKind::Gpl,
        notices_muted: false,
    }
}

fn manifest_of(id: &str, version: &str) -> dhruva_engine::plugins::package::Manifest {
    open_package(&good(id, version)).unwrap().manifest
}

#[test]
fn trust_new() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    let m = manifest_of("org.example.a", "1.0.0");
    assert_eq!(trust(&s, &m, &Signature::Unsigned).unwrap(), Trust::New);
    assert_eq!(
        trust(&s, &m, &Signature::Signed { key: [1; 32] }).unwrap(),
        Trust::New
    );
}

#[test]
fn trust_same_key_update() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    s.upsert(&installed("org.example.a", "1.0.0", Some([1; 32])))
        .unwrap();
    s.set_trusted_key("org.example.a", [1; 32]).unwrap();
    let m = manifest_of("org.example.a", "1.1.0");
    assert_eq!(
        trust(&s, &m, &Signature::Signed { key: [1; 32] }).unwrap(),
        Trust::SameKey
    );
}

#[test]
fn trust_different_key() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    s.upsert(&installed("org.example.a", "1.0.0", Some([1; 32])))
        .unwrap();
    s.set_trusted_key("org.example.a", [1; 32]).unwrap();
    let m = manifest_of("org.example.a", "1.1.0");
    assert_eq!(
        trust(&s, &m, &Signature::Signed { key: [2; 32] }).unwrap(),
        Trust::DifferentKey
    );
    // Dropping the signature of a signed plugin is also a change of author.
    assert_eq!(
        trust(&s, &m, &Signature::Unsigned).unwrap(),
        Trust::DifferentKey
    );
}

#[test]
fn trust_key_survives_removal() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    s.upsert(&installed("org.example.a", "1.0.0", Some([1; 32])))
        .unwrap();
    s.set_trusted_key("org.example.a", [1; 32]).unwrap();
    s.remove("org.example.a").unwrap();
    let m = manifest_of("org.example.a", "0.5.0");
    assert_eq!(
        trust(&s, &m, &Signature::Signed { key: [1; 32] }).unwrap(),
        Trust::SameKey
    );
    assert_eq!(
        trust(&s, &m, &Signature::Signed { key: [2; 32] }).unwrap(),
        Trust::DifferentKey
    );
}

#[test]
fn trust_unsigned_update() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    s.upsert(&installed("org.example.a", "1.0.0", None))
        .unwrap();
    let m = manifest_of("org.example.a", "1.0.1");
    assert_eq!(
        trust(&s, &m, &Signature::Unsigned).unwrap(),
        Trust::UnsignedUpdate
    );
    // An unsigned plugin is not taken over by a signed file.
    assert_eq!(
        trust(&s, &m, &Signature::Signed { key: [1; 32] }).unwrap(),
        Trust::DifferentKey
    );
}

#[test]
fn trust_downgrade_refused() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    s.upsert(&installed("org.example.a", "2.0.0", Some([1; 32])))
        .unwrap();
    s.set_trusted_key("org.example.a", [1; 32]).unwrap();
    for v in ["1.9.9", "2.0.0"] {
        let m = manifest_of("org.example.a", v);
        assert_eq!(
            trust(&s, &m, &Signature::Signed { key: [1; 32] }).unwrap(),
            Trust::Downgrade,
            "{v}"
        );
    }
    let m = manifest_of("org.example.a", "2.0.1");
    assert_eq!(
        trust(&s, &m, &Signature::Signed { key: [1; 32] }).unwrap(),
        Trust::SameKey
    );
}

#[test]
fn a_higher_build_number_is_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    // The installed version, the file's version and whether it goes on.
    for (have, file, newer) in [
        ("0.2.11", "0.2.11+7", true),
        ("0.2.11+7", "0.2.11+8", true),
        // Numbers, not text: 10 is above 9.
        ("0.2.11+9", "0.2.11+10", true),
        ("0.2.11+7", "0.2.12", true),
        ("0.2.11+7", "0.2.11+7", false),
        ("0.2.11+8", "0.2.11+7", false),
        ("0.2.11+7", "0.2.11", false),
        ("0.2.11+7", "0.2.10+99", false),
    ] {
        s.upsert(&installed("org.example.a", have, None)).unwrap();
        let want = if newer {
            Trust::UnsignedUpdate
        } else {
            Trust::Downgrade
        };
        assert_eq!(
            trust(
                &s,
                &manifest_of("org.example.a", file),
                &Signature::Unsigned
            )
            .unwrap(),
            want,
            "{file} over {have}"
        );
    }
}

#[test]
fn wildcard_on_public_suffix_refused() {
    for bad in [
        "*.com",
        "*.co.uk",
        "*.github.io",
        "*.nosuchtld",
        "*",
        "*.",
        "*.*.noaa.gov",
        "a.*.noaa.gov",
    ] {
        assert!(
            matches!(HostRule::parse(bad), Err(PackageError::BadManifest(_))),
            "{bad}"
        );
    }
    assert_eq!(
        HostRule::parse("*.noaa.gov").unwrap(),
        HostRule::Wildcard("noaa.gov".into())
    );
    assert_eq!(
        HostRule::parse("*.example.co.uk").unwrap(),
        HostRule::Wildcard("example.co.uk".into())
    );
    // The same through a package.
    let extra = "[permissions]\nnetwork = \"x\"\n[network]\nhosts = [\"*.com\"]\n";
    let m = manifest_with(
        "org.example.a",
        "A",
        "1.0.0",
        "0.2.0",
        "MIT",
        extra,
        &[("plugin.wasm", COMPONENT)],
    );
    assert!(matches!(
        open_package(&pkg_with_manifest(&m)),
        Err(PackageError::BadManifest(_))
    ));
}

#[test]
fn host_rules() {
    for bad in [
        "",
        "http://a.org",
        "a.org:8080",
        "a.org/x",
        "a b.org",
        "192.168.1.1",
        "-a.org",
        "a..org",
        "[::1]",
        "ex\u{e4}mple.org",
    ] {
        assert!(HostRule::parse(bad).is_err(), "{bad:?}");
    }
    let e = HostRule::parse("Api.Example.ORG").unwrap();
    assert_eq!(e, HostRule::Exact("api.example.org".into()));
    assert!(e.matches("api.example.org"));
    assert!(e.matches("API.example.org"));
    assert!(!e.matches("x.api.example.org"));
    let w = HostRule::parse("*.noaa.gov").unwrap();
    assert!(w.matches("www.noaa.gov"));
    assert!(w.matches("a.b.noaa.gov"));
    assert!(!w.matches("noaa.gov"));
    assert!(!w.matches("evilnoaa.gov"));
    assert!(!w.matches("noaa.gov.evil.org"));
}

#[test]
fn licence_kinds() {
    assert!(is_gpl_compatible("MIT"));
    assert_eq!(host_kind("MIT"), HostKind::Gpl);
    assert_eq!(host_kind("LicenseRef-Proprietary"), HostKind::Other);
    for ok in [
        "GPL-3.0-or-later",
        "GPL-3.0-only",
        "GPL-2.0-or-later",
        "LGPL-2.1-or-later",
        "LGPL-3.0-only",
        "AGPL-3.0-or-later",
        "MIT",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "Apache-2.0",
        "ISC",
        "Zlib",
        "MPL-2.0",
        "Unlicense",
        "0BSD",
        "Apache-2.0 OR MIT",
        "MIT OR LicenseRef-Proprietary",
        "(MIT AND ISC) OR LicenseRef-X",
        "GPL-3.0-or-later WITH GCC-exception-3.1",
        "mit",
        "GPL-3.0+",
    ] {
        assert!(is_gpl_compatible(ok), "{ok}");
    }
    for bad in [
        "",
        "LicenseRef-Proprietary",
        "LicenseRef-Anything",
        "Proprietary",
        "MIT AND LicenseRef-Proprietary",
        "GPL-2.0-only",
        "CC-BY-NC-4.0",
        "MIT OR",
        "(MIT",
        "MIT)",
        "AND MIT",
        "MIT MIT",
        "WITH",
    ] {
        assert!(!is_gpl_compatible(bad), "{bad:?}");
    }
    // Hostile nesting does not overflow the stack.
    let deep = format!("{}MIT{}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(!is_gpl_compatible(&deep));
    assert!(!is_gpl_compatible(&"MIT OR ".repeat(100_000)));
}

// ---- fix round 1 ----

/// A zip with no local data: `n` central-directory records, `extra` bytes of
/// extra field in each, and an end record that tells the truth about them.
fn directory_only_zip(n: usize, extra: usize) -> Vec<u8> {
    let mut cd = Vec::new();
    for i in 0..n {
        let name = format!("f{i}");
        cd.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        cd.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // versions..time
        cd.extend_from_slice(&[0; 12]); // crc, sizes
        cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
        cd.extend_from_slice(&(extra as u16).to_le_bytes());
        cd.extend_from_slice(&[0; 2 + 2 + 2 + 4 + 4]); // comment, disk, attrs, offset
        cd.extend_from_slice(name.as_bytes());
        cd.extend(std::iter::repeat_n(0u8, extra));
    }
    let mut z = cd.clone();
    z.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0]);
    z.extend_from_slice(&(n.min(0xffff) as u16).to_le_bytes());
    z.extend_from_slice(&(n.min(0xffff) as u16).to_le_bytes());
    z.extend_from_slice(&(cd.len() as u32).to_le_bytes());
    z.extend_from_slice(&0u32.to_le_bytes());
    z.extend_from_slice(&[0, 0]);
    z
}

#[test]
fn huge_entry_count_is_refused_from_the_end_record_alone() {
    let z = directory_only_zip(100_000, 0);
    let t = std::time::Instant::now();
    assert_eq!(open_package(&z).unwrap_err(), PackageError::TooManyEntries);
    // Hang guard only (CI never checks tight times): reading 100,000
    // directory records instead of refusing from the end record would
    // still be caught by the error kind above.
    assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
}

#[test]
fn big_central_directory_is_refused() {
    // 64 entries, 60 KiB of extra field each: 3.8 MiB of directory.
    let z = directory_only_zip(64, 60_000);
    assert_eq!(open_package(&z).unwrap_err(), PackageError::TooBig);
}

#[test]
fn directory_must_end_at_the_end_record() {
    let mut z = good("org.example.a", "1.0.0");
    // Junk between the central directory and the end record.
    let at = z.len() - 22;
    z.splice(at..at, [0u8; 7]);
    assert!(matches!(
        open_package(&z),
        Err(PackageError::BadManifest(_))
    ));
    // A comment after the end record.
    let mut z = good("org.example.a", "1.0.0");
    let n = z.len();
    z[n - 2] = 3;
    z.extend_from_slice(b"abc");
    assert!(matches!(
        open_package(&z),
        Err(PackageError::BadManifest(_))
    ));
}

#[test]
fn zip64_is_refused() {
    // 0xFFFFFFFF in the directory size or offset marks zip64.
    for (from, to) in [(10, 6), (6, 2)] {
        let mut z = good("org.example.a", "1.0.0");
        let n = z.len();
        z[n - from..n - to].copy_from_slice(&[0xff; 4]);
        assert!(
            matches!(open_package(&z), Err(PackageError::BadManifest(_))),
            "{from}"
        );
    }
}

#[test]
fn licence_exceptions_are_an_allowlist() {
    assert_eq!(host_kind("Apache-2.0 WITH Commons-Clause"), HostKind::Other);
    assert_eq!(
        host_kind("MIT WITH Some-Unknown-Exception"),
        HostKind::Other
    );
    assert_eq!(host_kind("Apache-2.0 WITH LLVM-exception"), HostKind::Gpl);
    for e in [
        "Classpath-exception-2.0",
        "LLVM-exception",
        "GCC-exception-3.1",
        "Autoconf-exception-3.0",
        "Bison-exception-2.2",
        "Font-exception-2.0",
        "OpenJDK-assembly-exception-1.0",
        "Universal-FOSS-exception-1.0",
    ] {
        assert!(
            is_gpl_compatible(&format!("GPL-3.0-or-later WITH {e}")),
            "{e}"
        );
    }
    // An OR with a good branch still works; AND with a bad exception does not.
    assert!(is_gpl_compatible("MIT OR Apache-2.0 WITH Commons-Clause"));
    assert!(!is_gpl_compatible("MIT AND Apache-2.0 WITH Commons-Clause"));
}

#[test]
fn invisible_characters_are_refused_in_text_fields() {
    let bads = [
        "Anchor watch\u{200B}",
        "\u{202E}Anchor watch",
        "An\u{2066}chor watch",
        "\u{FEFF}Anchor watch",
        "Anchor\u{00AD} watch",
        "Anchor\u{2060}watch",
        "Anchor watch\u{2028}",
    ];
    for b in bads {
        let m = manifest(
            "org.example.x",
            b,
            "1.0.0",
            "0.2.0",
            &[("plugin.wasm", COMPONENT)],
        );
        assert!(
            matches!(
                open_package(&pkg_with_manifest(&m)),
                Err(PackageError::BadManifest(_))
            ),
            "name {b:?}"
        );
        let m = manifest(
            "org.example.x",
            "Fine",
            "1.0.0",
            "0.2.0",
            &[("plugin.wasm", COMPONENT)],
        )
        .replace("A. Author", b);
        assert!(
            matches!(
                open_package(&pkg_with_manifest(&m)),
                Err(PackageError::BadManifest(_))
            ),
            "author {b:?}"
        );
        let m = manifest(
            "org.example.x",
            "Fine",
            "1.0.0",
            "0.2.0",
            &[("plugin.wasm", COMPONENT)],
        )
        .replace("A test plugin.", b);
        assert!(
            matches!(
                open_package(&pkg_with_manifest(&m)),
                Err(PackageError::BadManifest(_))
            ),
            "description {b:?}"
        );
        let extra = format!("[permissions]\nposition = \"{b}\"\n");
        let m = manifest_with(
            "org.example.x",
            "Fine",
            "1.0.0",
            "0.2.0",
            "MIT",
            &extra,
            &[("plugin.wasm", COMPONENT)],
        );
        assert!(
            matches!(
                open_package(&pkg_with_manifest(&m)),
                Err(PackageError::BadManifest(_))
            ),
            "reason {b:?}"
        );
    }
    // Ordinary non-ASCII letters stay fine.
    let m = manifest(
        "org.example.x",
        "Marée",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT)],
    );
    assert!(open_package(&pkg_with_manifest(&m)).is_ok());
}

#[test]
fn trust_fails_closed_on_store_errors() {
    use rusqlite::{Connection, params};
    let m = manifest_of("org.example.a", "1.1.0");
    let sig = Signature::Signed { key: [1; 32] };
    let raw_row = |dir: &std::path::Path, version: &str, source: &str| {
        let c = Connection::open(dir.join("plugins.sqlite")).unwrap();
        c.execute(
            "INSERT INTO plugins (id, version, sha256, key, source, on_, granted, revoked, \
             memory_bytes, storage_bytes, licence, host, notices_muted) \
             VALUES ('org.example.a', ?1, ?2, NULL, ?3, 1, '', '', 1, 1, 'MIT', 'gpl', 0)",
            params![version, &[0u8; 32][..], source],
        )
        .unwrap();
    };
    // A stored row that fails its checks.
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    raw_row(dir.path(), "1.0.0", "carrier-pigeon");
    assert!(trust(&s, &m, &sig).is_err());
    // An installed version that is not semver: the downgrade check cannot run.
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    raw_row(dir.path(), "banana", "file");
    assert!(trust(&s, &m, &sig).is_err());
    // A trusted key of the wrong length.
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    c.execute(
        "INSERT INTO trusted_keys (id, key) VALUES ('org.example.a', ?1)",
        params![&[1u8; 5][..]],
    )
    .unwrap();
    assert!(trust(&s, &m, &sig).is_err());
}

// ---- fix round 2 ----

/// A file whose real end record points at a directory range with no
/// `PK\1\2`, with a fake zip64 locator, zip64 record and end record (five
/// million entries) before it. A reader that falls back to an earlier end
/// record would try to load five million entries.
fn fallback_bypass_zip() -> Vec<u8> {
    // 200,000 directory records (the zip crate checks the claimed count
    // against the size of the directory), then a zip64 end record that
    // claims them.
    const N: u64 = 200_000;
    let mut f = directory_only_zip(N as usize, 0);
    f.truncate(f.len() - 22);
    let cdfh_len = f.len() as u64;
    let eocd64_at = f.len() as u64;
    f.extend_from_slice(&[0x50, 0x4b, 0x06, 0x06]);
    f.extend_from_slice(&44u64.to_le_bytes());
    f.extend_from_slice(&[45, 0, 45, 0]);
    f.extend_from_slice(&[0; 8]);
    f.extend_from_slice(&N.to_le_bytes());
    f.extend_from_slice(&N.to_le_bytes());
    f.extend_from_slice(&cdfh_len.to_le_bytes());
    f.extend_from_slice(&0u64.to_le_bytes());
    // zip64 locator
    f.extend_from_slice(&[0x50, 0x4b, 0x06, 0x07]);
    f.extend_from_slice(&0u32.to_le_bytes());
    f.extend_from_slice(&eocd64_at.to_le_bytes());
    f.extend_from_slice(&1u32.to_le_bytes());
    // fake end record asking for zip64
    f.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    f.extend_from_slice(&[0xff; 8]);
    f.extend_from_slice(&[0, 0]);
    // our end record: one entry, directory range = everything after the records
    let n = (f.len() as u64 - cdfh_len) as u32;
    f.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 1, 0, 1, 0]);
    f.extend_from_slice(&n.to_le_bytes());
    f.extend_from_slice(&(cdfh_len as u32).to_le_bytes());
    f.extend_from_slice(&[0, 0]);
    f
}

#[test]
fn hidden_zip64_end_record_is_refused() {
    let z = fallback_bypass_zip();
    let t = std::time::Instant::now();
    assert!(matches!(
        open_package(&z),
        Err(PackageError::BadManifest(_))
    ));
    assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
}

#[test]
fn another_end_record_or_locator_in_the_tail_is_refused() {
    for sig in [
        [0x50u8, 0x4b, 0x05, 0x06],
        [0x50, 0x4b, 0x06, 0x07],
        [0x50, 0x4b, 0x06, 0x06],
    ] {
        // Otherwise valid: a listed data file that happens to hold the bytes.
        let mut data = b"data ".to_vec();
        data.extend_from_slice(&sig);
        data.extend_from_slice(b" more");
        let m = manifest(
            "org.example.a",
            "A",
            "1.0.0",
            "0.2.0",
            &[("plugin.wasm", COMPONENT), ("d.bin", &data)],
        );
        let z = zip_of(&[
            ("plugin.toml", m.as_bytes()),
            ("plugin.wasm", COMPONENT),
            ("d.bin", &data),
        ]);
        assert!(
            matches!(open_package(&z), Err(PackageError::BadManifest(_))),
            "{sig:?}"
        );
    }
}

#[test]
fn empty_zip_is_refused() {
    let z = zip_of(&[]);
    assert!(matches!(
        open_package(&z),
        Err(PackageError::BadManifest(_))
    ));
}

// ---- streaming from a file ----

#[test]
fn package_file_opens_like_the_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = good("org.example.f", "1.0.0");
    let p = dir.path().join("a.dhruvaplugin");
    std::fs::write(&p, &bytes).unwrap();
    let from_file = dhruva_engine::plugins::package::open_package_file(&p).unwrap();
    let from_bytes = open_package(&bytes).unwrap();
    assert_eq!(from_file.manifest, from_bytes.manifest);
    assert_eq!(from_file.files, from_bytes.files);
    assert!(dhruva_engine::plugins::package::open_package_file(&dir.path().join("none")).is_err());
}

#[test]
fn package_file_refuses_what_the_bytes_refuse() {
    let dir = tempfile::tempdir().unwrap();
    let mut z = good("org.example.f", "1.0.0");
    let at = z.len() - 22;
    z.splice(at..at, [0u8; 7]);
    let p = dir.path().join("b.dhruvaplugin");
    std::fs::write(&p, &z).unwrap();
    assert!(matches!(
        dhruva_engine::plugins::package::open_package_file(&p),
        Err(PackageError::BadManifest(_))
    ));
    let d = directory_only_zip(100_000, 0);
    std::fs::write(&p, &d).unwrap();
    assert_eq!(
        dhruva_engine::plugins::package::open_package_file(&p).unwrap_err(),
        PackageError::TooManyEntries
    );
}

#[test]
fn big_listed_files_are_hashed_not_kept() {
    // A 20 MiB listed file: checked, and not in `files`.
    let big = vec![7u8; 20 << 20];
    let m = manifest(
        "org.example.big",
        "Big",
        "1.0.0",
        "0.2.0",
        &[("plugin.wasm", COMPONENT), ("data/big.bin", &big)],
    );
    let z = zip_of(&[
        ("plugin.toml", m.as_bytes()),
        ("plugin.wasm", COMPONENT),
        ("data/big.bin", &big),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("c.dhruvaplugin");
    std::fs::write(&p, &z).unwrap();
    let pkg = dhruva_engine::plugins::package::open_package_file(&p).unwrap();
    assert_eq!(pkg.files.len(), 1);
    assert!(pkg.files.contains_key("plugin.wasm"));
    // A flipped byte in it is refused.
    let mut bad = z.clone();
    let at = bad.windows(4).position(|w| w == [7, 7, 7, 7]).unwrap();
    bad[at] = 8;
    std::fs::write(&p, &bad).unwrap();
    // (The zip's own checksum or the manifest's hash catches it.)
    assert!(dhruva_engine::plugins::package::open_package_file(&p).is_err());
}

fn open_with_extra(extra: &str) -> Result<dhruva_engine::plugins::package::Package, PackageError> {
    let m = manifest_with(
        "org.example.h",
        "Wx",
        "1.0.0",
        "0.2.0",
        "MIT",
        extra,
        &[("plugin.wasm", COMPONENT)],
    );
    open_package(&pkg_with_manifest(&m))
}

#[test]
fn a_manifest_may_name_only_https_hosts() {
    const WHY: &str = "Plugins may only use https:// addresses.";
    let net =
        |hosts: &str| format!("[permissions]\nnetwork = \"x\"\n[network]\nhosts = [{hosts}]\n");
    // An address with a scheme: refused, with the one sentence.
    for h in [
        "http://a.example.org",
        "HTTP://a.example.org/x",
        "ftp://a.example.org",
        "ws://a.example.org",
    ] {
        let r = open_with_extra(&net(&format!("\"{h}\"")));
        let Err(PackageError::BadManifest(m)) = r else {
            panic!("{h}: {r:?}")
        };
        assert_eq!(m, WHY, "{h}");
    }
    // Plain host names are what a manifest holds.
    assert!(open_with_extra(&net("\"a.example.org\"")).is_ok());
    // The old plain-http list is gone: a manifest with it is refused.
    let extra = format!(
        "{}http_hosts = [\"a.example.org\"]\n",
        net("\"a.example.org\"")
    );
    assert!(matches!(
        open_with_extra(&extra),
        Err(PackageError::BadManifest(_))
    ));
}

/// The sample plugin's own `plugin.toml` (what the author guide shows) is
/// accepted once the packer's `[files]` table is added.
#[test]
fn sample_plugin_manifest_is_accepted() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../plugins/range-rings/plugin.toml"
    );
    let mut m = std::fs::read_to_string(path).unwrap();
    m.push_str(&format!(
        "\n[files]\n\"plugin.wasm\" = \"{}\"\n",
        sha(COMPONENT)
    ));
    let z = zip_of(&[("plugin.toml", m.as_bytes()), ("plugin.wasm", COMPONENT)]);
    let p = open_package(&z).unwrap();
    assert_eq!(p.manifest.id, "org.example.range-rings");
    assert_eq!(p.manifest.licence, "MIT");
    let perms: Vec<_> = p.manifest.permissions.iter().map(|(p, _)| *p).collect();
    assert_eq!(perms, vec![Permission::Position, Permission::RoutesRead]);
}
