// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin folders: where a plugin's files live, and the compile cache.
//!
//! ```text
//! <data>/plugins/cache.key            32 random bytes, mode 0600, made once
//! <data>/plugins/<id>/package.dhruvaplugin
//!                    /plugin.toml     the manifest, kept for the screens
//!                    /plugin.wasm     the component, checked against the record
//!                    /compiled.bin    the compile cache (see below)
//!                    /data/           the plugin's own folder
//! ```
//!
//! # The compile cache
//!
//! `compiled.bin` is `"DHCC0001"`, a 32-byte HMAC-SHA256 and the compiled
//! bytes. The HMAC is keyed by `cache.key` and covers (length-prefixed) the
//! compiled bytes, the sha256 of the component they were made from, the
//! compiler id and the CPU triple. The host hands compiled bytes to
//! Wasmtime's `deserialize`, which trusts them, so only bytes this engine
//! made on this device for this very component may reach it. A file that
//! fails the check, or cannot be read, is dropped and the plugin compiles
//! again: no strike, it is nobody's fault.
//!
//! # Crash safety
//!
//! An install writes `*.new` files, then commits by writing the plugin's
//! record (whose `sha256` is the component's), then moves the files into
//! place ([`PackageCode::recover`]). When the engine starts, for each plugin
//! whose `*.new` files exist: if `plugin.wasm.new` is the component the record names, the
//! move is finished (a crash after the commit); otherwise they are deleted
//! (a crash before it). The old plugin keeps working in the second case.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use super::package::MAX_WASM_BYTES;
use super::{PluginCode, PluginStore, lock};

pub(crate) const PACKAGE: &str = "package.dhruvaplugin";
pub(crate) const MANIFEST: &str = "plugin.toml";
pub(crate) const WASM: &str = "plugin.wasm";
pub(crate) const COMPILED: &str = "compiled.bin";
pub(crate) const NEW: &str = ".new";
const MAGIC: &[u8; 8] = b"DHCC0001";
/// The most compiled bytes kept: what the host may send in one message.
const MAX_COMPILED_BYTES: u64 = dhruva_plugin_protocol::MAX_HOST_MSG_BODY as u64;

/// Names the compiler for the cache check. The engine never links Wasmtime
/// (spec §6.1), so this is a constant kept in step with the host's
/// `wasmtime` major version, plus this crate's version. Wasmtime itself
/// refuses bytes of another version, so a stale value costs a failed
/// deserialize and a recompile, not unsafety.
const COMPILER_ID: &str = concat!("wasmtime-48/dhruva-engine-", env!("CARGO_PKG_VERSION"));

/// The device's CPU triple, as far as the engine knows it.
fn cpu_triple() -> String {
    format!(
        "{}-{}-{}",
        std::env::consts::ARCH,
        std::env::consts::OS,
        if cfg!(target_endian = "little") {
            "le"
        } else {
            "be"
        }
    )
}

/// A plugin id that is safe as a folder name.
pub(crate) fn valid_folder_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
        && !id.starts_with('.')
}

/// Write a file so that a crash leaves the old one or the whole new one.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let r = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

pub(crate) fn sha256_of(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// sha256 of a file, streamed.
pub(crate) fn sha256_file(path: &Path) -> io::Result<([u8; 32], u64)> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((h.finalize().into(), n))
}

/// The plugin folders, as the supervisor's [`PluginCode`].
pub(crate) struct PackageCode {
    root: PathBuf,
    store: Arc<PluginStore>,
    key: Mutex<Option<[u8; 32]>>,
}

impl PackageCode {
    pub fn new(root: PathBuf, store: Arc<PluginStore>) -> Self {
        PackageCode {
            root,
            store,
            key: Mutex::new(None),
        }
    }

    /// The folder that holds every plugin's folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn folder(&self, id: &str) -> io::Result<PathBuf> {
        if !valid_folder_id(id) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "bad plugin id"));
        }
        Ok(self.root.join(id))
    }

    /// The cache key: read, or made once. `None` if it cannot be had (then
    /// there is no cache).
    fn cache_key(&self) -> Option<[u8; 32]> {
        let mut g = lock(&self.key);
        if let Some(k) = *g {
            return Some(k);
        }
        let k = self.load_or_make_key().ok()?;
        *g = Some(k);
        Some(k)
    }

    fn load_or_make_key(&self) -> io::Result<[u8; 32]> {
        let path = self.root.join("cache.key");
        let read = || -> io::Result<Option<[u8; 32]>> {
            match fs::read(&path) {
                Ok(v) => Ok(<[u8; 32]>::try_from(v.as_slice()).ok()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            }
        };
        if let Some(k) = read()? {
            return Ok(k);
        }
        fs::create_dir_all(&self.root)?;
        let mut k = [0u8; 32];
        getrandom::getrandom(&mut k).map_err(|e| io::Error::other(e.to_string()))?;
        // Written under a private name, then linked into place: the key
        // file appears whole, with mode 0600, and only once.
        let tmp = self
            .root
            .join(format!("cache.key.{}.tmp", std::process::id()));
        let _ = fs::remove_file(&tmp);
        {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(&k)?;
            f.sync_all()?;
        }
        let linked = fs::hard_link(&tmp, &path);
        let _ = fs::remove_file(&tmp);
        match linked {
            Ok(()) => Ok(k),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => match read()? {
                Some(k) => Ok(k),
                // Wrong length: replace it. Every cache becomes a miss.
                None => {
                    let tmp2 = self.root.join("cache.key.new");
                    let _ = fs::remove_file(&tmp2);
                    let mut f = fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .mode(0o600)
                        .open(&tmp2)?;
                    f.write_all(&k)?;
                    f.sync_all()?;
                    fs::rename(&tmp2, &path)?;
                    Ok(k)
                }
            },
            Err(e) => Err(e),
        }
    }

    fn mac(&self, key: &[u8; 32], payload: &[u8], wasm_sha: &[u8; 32]) -> Hmac<Sha256> {
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any key length");
        let mut field = |b: &[u8]| {
            m.update(&(b.len() as u64).to_le_bytes());
            m.update(b);
        };
        field(payload);
        field(wasm_sha);
        field(COMPILER_ID.as_bytes());
        field(cpu_triple().as_bytes());
        m
    }

    /// Finish or undo an install that a crash cut short (see the module
    /// docs). Runs once for each plugin when the engine starts, and at the
    /// end of an install. It must never run while an install is writing.
    pub fn recover(&self, id: &str) {
        self.recover_inner(id, None);
    }

    /// `stop_after`: stop after that many renames (a crash, in tests).
    pub(crate) fn recover_inner(&self, id: &str, stop_after: Option<usize>) {
        let Ok(dir) = self.folder(id) else {
            return;
        };
        let new_wasm = dir.join(format!("{WASM}{NEW}"));
        let names = [PACKAGE, MANIFEST, WASM];
        let any_new =
            new_wasm.exists() || names.iter().any(|n| dir.join(format!("{n}{NEW}")).exists());
        if !any_new {
            return;
        }
        let row_sha = self.store.get(id).ok().flatten().map(|r| r.sha256);
        let forward = match (row_sha, sha256_file(&new_wasm)) {
            (Some(want), Ok((got, _))) => want == got,
            _ => false,
        };
        if forward {
            let _ = fs::remove_file(dir.join(COMPILED));
            // `plugin.wasm` moves last: while `plugin.wasm.new` exists this
            // decision is the same, and once it is gone everything else
            // has already moved.
            let mut done = 0;
            for n in [MANIFEST, PACKAGE, WASM] {
                let from = dir.join(format!("{n}{NEW}"));
                if from.exists() {
                    if stop_after == Some(done) {
                        return;
                    }
                    if n == WASM {
                        // The other moves reach the disk before this one.
                        if let Ok(d) = fs::File::open(&dir) {
                            let _ = d.sync_all();
                        }
                    }
                    let _ = fs::rename(&from, dir.join(n));
                    done += 1;
                }
            }
        } else {
            for n in names {
                let _ = fs::remove_file(dir.join(format!("{n}{NEW}")));
            }
        }
    }
}

impl PluginCode for PackageCode {
    fn wasm(&self, id: &str) -> io::Result<Vec<u8>> {
        let dir = self.folder(id)?;
        let row = self
            .store
            .get(id)
            .map_err(|e| io::Error::other(e.to_string()))?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not installed"))?;
        let path = dir.join(WASM);
        let len = fs::metadata(&path)?.len();
        if len > MAX_WASM_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "file too large"));
        }
        let bytes = fs::read(&path)?;
        if sha256_of(&bytes) != row.sha256 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the plugin file is not the one that was installed",
            ));
        }
        Ok(bytes)
    }

    fn compiled(&self, id: &str, wasm_sha256: &[u8; 32]) -> Option<Vec<u8>> {
        let path = self.folder(id).ok()?.join(COMPILED);
        let len = fs::metadata(&path).ok()?.len();
        let good = (|| {
            if len < (MAGIC.len() + 32) as u64
                || len > MAX_COMPILED_BYTES + (MAGIC.len() + 32) as u64
            {
                return None;
            }
            let key = self.cache_key()?;
            let raw = fs::read(&path).ok()?;
            if &raw[..MAGIC.len()] != MAGIC {
                return None;
            }
            let (tag, payload) = raw[MAGIC.len()..].split_at(32);
            self.mac(&key, payload, wasm_sha256)
                .verify_slice(tag)
                .ok()?;
            Some(payload.to_vec())
        })();
        if good.is_none() {
            // Gone, so the compile that follows can write a good one.
            let _ = fs::remove_file(&path);
        }
        good
    }

    fn store_compiled(&self, id: &str, wasm_sha256: &[u8; 32], bytes: &[u8]) {
        let Ok(dir) = self.folder(id) else {
            return;
        };
        // Only for the component that is installed now: a late answer for
        // an older one must not become the new one's cache.
        match self.store.get(id) {
            Ok(Some(row)) if &row.sha256 == wasm_sha256 => {}
            _ => return,
        }
        if bytes.len() as u64 > MAX_COMPILED_BYTES || !dir.is_dir() {
            return;
        }
        let Some(key) = self.cache_key() else {
            return;
        };
        let tag = self.mac(&key, bytes, wasm_sha256).finalize().into_bytes();
        let mut file = Vec::with_capacity(MAGIC.len() + 32 + bytes.len());
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&tag);
        file.extend_from_slice(bytes);
        if let Err(e) = write_atomic(&dir.join(COMPILED), &file) {
            eprintln!("dhruva: plugin {id}: cannot keep the compiled code: {e}");
        }
    }

    fn discard_compiled(&self, id: &str) {
        if let Ok(dir) = self.folder(id) {
            let _ = fs::remove_file(dir.join(COMPILED));
        }
    }

    fn clear_compiled(&self) {
        let Ok(rd) = fs::read_dir(&self.root) else {
            return;
        };
        for e in rd.flatten() {
            let _ = fs::remove_file(e.path().join(COMPILED));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::{HostKind, InstallSource, InstalledPlugin};

    fn row(id: &str, wasm: &[u8]) -> InstalledPlugin {
        InstalledPlugin {
            id: id.into(),
            version: "2.0.0".into(),
            sha256: sha256_of(wasm),
            key: None,
            source: InstallSource::File,
            on: true,
            granted: vec![],
            revoked: vec![],
            memory_bytes: 1 << 20,
            storage_bytes: 1 << 20,
            licence: "MIT".into(),
            host: HostKind::Gpl,
            notices_muted: false,
        }
    }

    /// A crash after any number of renames, then a restart: the files are
    /// all v2 (the record is v2), never v2 code beside v1's manifest.
    #[test]
    fn crash_between_renames_never_mixes_versions() {
        for stop in 0..=3 {
            let tmp = tempfile::tempdir().unwrap();
            let store = Arc::new(PluginStore::open(tmp.path()).unwrap());
            let code = PackageCode::new(tmp.path().join("plugins"), store.clone());
            let id = "org.example.a";
            let dir = tmp.path().join("plugins").join(id);
            fs::create_dir_all(&dir).unwrap();
            let (w1, w2) = (b"wasm one".to_vec(), b"wasm two".to_vec());
            store.upsert(&row(id, &w2)).unwrap(); // the commit happened
            for (n, v1, v2) in [
                (WASM, &w1[..], &w2[..]),
                (MANIFEST, b"m1", b"m2"),
                (PACKAGE, b"p1", b"p2"),
            ] {
                fs::write(dir.join(n), v1).unwrap();
                fs::write(dir.join(format!("{n}{NEW}")), v2).unwrap();
            }
            code.recover_inner(id, Some(stop)); // crash
            code.recover(id); // restart
            assert_eq!(fs::read(dir.join(WASM)).unwrap(), w2, "stop {stop}");
            assert_eq!(fs::read(dir.join(MANIFEST)).unwrap(), b"m2", "stop {stop}");
            assert_eq!(fs::read(dir.join(PACKAGE)).unwrap(), b"p2", "stop {stop}");
            for n in [WASM, MANIFEST, PACKAGE] {
                assert!(!dir.join(format!("{n}{NEW}")).exists(), "stop {stop}");
            }
        }
    }

    #[test]
    fn the_compile_cache_limit_is_the_protocol_limit() {
        assert_eq!(
            MAX_COMPILED_BYTES as usize,
            dhruva_plugin_protocol::MAX_HOST_MSG_BODY
        );
        const {
            assert!(
                dhruva_plugin_protocol::MAX_HOST_MSG_BODY * 2 <= crate::plugins::MSG_COST_MAX,
                "the engine's reader would refuse a message at the limit"
            );
        }
    }
}
