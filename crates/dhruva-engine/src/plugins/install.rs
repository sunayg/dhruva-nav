// SPDX-License-Identifier: GPL-3.0-or-later

//! Install, update, remove and the list of plugins (spec §8.2–§8.4).
//!
//! # Memory
//!
//! A package is never held whole. [`inspect`] streams it (see
//! `package::open_package_file`), hashes it once more for the offer, and
//! keeps only the path and that hash. [`install`] copies the file into the
//! plugin's folder while hashing it again: a file that changed since the
//! offer is refused, and every later step reads the private copy.
//!
//! # Atomic files
//!
//! Files go to `*.new` names (fsynced), the plugin's record is written (the
//! commit), and then [`PackageCode::recover`] moves them into place. A crash
//! at any point leaves the old plugin working or nothing half-installed (see
//! `code.rs`).

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use dhruva_plugin_protocol::Permission;
use sha2::{Digest, Sha256};

use super::code::{
    MANIFEST, NEW, PACKAGE, PackageCode, WASM, sha256_file, sha256_of, valid_folder_id,
};
use super::package::{
    self, HostRule, MAX_PACKAGE_BYTES, Manifest, Signature, Trust, host_kind, open_package_file,
    read_manifest,
};
use super::{
    HostKind, InstallSource, InstalledPlugin, PluginManager, PluginState, PluginStore, lock,
};
use crate::error::EngineError;

type Result<T> = std::result::Result<T, EngineError>;

/// Offers held at once; a fifth drops the oldest.
const MAX_OFFERS: usize = 4;
/// How long an offer waits for a yes.
const OFFER_LIFE: Duration = Duration::from_secs(600);

/// What the install screen shows (spec §8.2).
#[derive(Debug, Clone)]
pub struct InstallOffer {
    pub token: u64,
    pub manifest: Manifest,
    pub signature: Signature,
    pub trust: Trust,
    /// Permissions this version asks for that the installed one did not
    /// have (all of them for a new plugin).
    pub new_permissions: Vec<Permission>,
    /// Network hosts that are new in the same way.
    pub new_hosts: Vec<HostRule>,
    /// On an update that raises `memory`: what the installed version had.
    /// `None` for a new plugin, and when the limit is the same or lower.
    pub memory_raised_from_bytes: Option<u64>,
    /// The same for `storage`.
    pub storage_raised_from_bytes: Option<u64>,
    /// "It can send your boat's position to: …" (§8.2).
    pub position_and_network: bool,
}

impl InstallOffer {
    /// Does this update ask for more than the installed version had: a
    /// permission, a host, memory or storage (spec §8.3)? Always false for
    /// a new plugin: all of it is new there, and the screen says so.
    /// (Tests use it as the oracle; the screen reads the fields.)
    pub fn widens(&self) -> bool {
        self.trust != Trust::New
            && (!self.new_permissions.is_empty()
                || !self.new_hosts.is_empty()
                || self.memory_raised_from_bytes.is_some()
                || self.storage_raised_from_bytes.is_some())
    }
}

/// An offer the engine holds: the checked facts, not the file.
pub(crate) struct Held {
    token: u64,
    path: PathBuf,
    file_sha256: [u8; 32],
    file_len: u64,
    manifest_sha256: [u8; 32],
    at: Duration,
    offer: InstallOffer,
}

/// One row of Settings → Plugins.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    /// The icon name from the installed `plugin.toml`, if it has one.
    pub icon: Option<String>,
    pub version: String,
    pub author: String,
    pub licence: String,
    pub signed: bool,
    /// 8 groups of 4 hex digits.
    pub key_fingerprint: Option<String>,
    pub state: PluginState,
    /// Permission, the plugin's reason, granted.
    pub permissions: Vec<(Permission, String, bool)>,
    /// What the host last reported for it.
    pub memory_bytes: u64,
    pub storage_used_bytes: u64,
    pub storage_bytes: u64,
    pub built_in: bool,
    pub host: HostKind,
    pub notices_muted: bool,
}

fn invalid(s: impl Into<String>) -> EngineError {
    EngineError::InvalidInput(s.into())
}

fn bad_file(s: impl Into<String>) -> EngineError {
    EngineError::BadFile(s.into())
}

fn pkg_err(e: package::PackageError) -> EngineError {
    bad_file(e.to_string())
}

/// [`verify`] with the project keys this manager uses.
fn verify_for(
    m: &PluginManager,
    pkg: &package::Package,
) -> std::result::Result<Signature, package::PackageError> {
    package::verify_with(pkg, m.shared.project_keys())
}

fn files(m: &PluginManager) -> Result<(&Arc<PluginStore>, &Arc<PackageCode>)> {
    match (m.store(), m.shared.files.as_ref()) {
        (Some(s), Some(f)) => Ok((s, f)),
        _ => Err(invalid("plugins are not available")),
    }
}

fn token() -> u64 {
    loop {
        let mut b = [0u8; 8];
        if getrandom::getrandom(&mut b).is_err() {
            // Without randomness the clock still makes tokens that differ.
            let n = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64);
            return n | 1;
        }
        let t = u64::from_le_bytes(b);
        if t != 0 {
            return t;
        }
    }
}

fn prune(q: &mut VecDeque<Held>, now: Duration) {
    q.retain(|h| now.saturating_sub(h.at) < OFFER_LIFE);
}

/// What the installed version had, to show only what an update adds.
struct Installed {
    /// Permissions it was granted (revoked ones count: the person chose
    /// that, and an update does not ask for them again).
    granted: Vec<Permission>,
    /// Its hosts, if its manifest could be read. `None`: every host of the
    /// update is new (fail safe).
    hosts: Option<Vec<HostRule>>,
    memory_bytes: u64,
    storage_bytes: u64,
}

fn installed_asks(store: &PluginStore, code: &PackageCode, id: &str) -> Result<Option<Installed>> {
    let Some(row) = store.get(id)? else {
        return Ok(None);
    };
    let hosts = code
        .folder(id)
        .ok()
        .and_then(|d| fs::read(d.join(MANIFEST)).ok())
        .and_then(|b| read_manifest(&b).ok())
        .map(|m| m.hosts);
    Ok(Some(Installed {
        granted: row.granted,
        hosts,
        memory_bytes: row.memory_bytes,
        storage_bytes: row.storage_bytes,
    }))
}

/// What a version asks for beyond the installed one.
#[derive(Debug, Clone, PartialEq)]
struct Widening {
    permissions: Vec<Permission>,
    hosts: Vec<HostRule>,
    memory_from: Option<u64>,
    storage_from: Option<u64>,
}

/// Compare a manifest with what is installed (`None`: a new plugin, where
/// everything is new and no limit counts as raised).
///
/// Every field of the manifest is named here, so a new one cannot be added
/// without deciding whether it widens what a plugin may do:
///
/// - widens: `permissions` (a new one), `hosts` (a rule not in the old
///   list, a wider rule for the same name included), `memory_bytes` and
///   `storage_bytes` (higher than installed);
/// - does not widen: `id` (the same, by definition), `name`, `version`
///   (only checked for a downgrade), `api` (the interface the code was
///   built for; it only has to be one the host supports, and grants
///   nothing), `author` (a different *signing key* is `Trust::DifferentKey`,
///   which has its own warning), `licence` (picks which host process runs
///   the plugin, and grants nothing), `source`, `description`, `icon` (a picture's name), and `files`
///   (the code's hash: new code on every update is what an update is).
fn widening(old: Option<&Installed>, m: &Manifest) -> Widening {
    let Manifest {
        id: _,
        name: _,
        version: _,
        api: _,
        author: _,
        licence: _,
        source: _,
        description: _,
        icon: _,
        permissions,
        hosts,
        memory_bytes,
        storage_bytes,
        files: _,
    } = m;
    Widening {
        permissions: permissions
            .iter()
            .map(|(p, _)| *p)
            .filter(|p| old.is_none_or(|o| !o.granted.contains(p)))
            .collect(),
        hosts: hosts
            .iter()
            .filter(|h| match old {
                Some(Installed {
                    hosts: Some(had), ..
                }) => !had.contains(h),
                Some(Installed { hosts: None, .. }) | None => true,
            })
            .cloned()
            .collect(),
        memory_from: old.map(|o| o.memory_bytes).filter(|had| memory_bytes > had),
        storage_from: old
            .map(|o| o.storage_bytes)
            .filter(|had| storage_bytes > had),
    }
}

pub(crate) fn inspect(m: &PluginManager, path: &Path) -> Result<InstallOffer> {
    let (store, code) = files(m)?;
    let pkg = open_package_file(path).map_err(pkg_err)?;
    let signature = verify_for(m, &pkg).map_err(pkg_err)?;
    let trust = package::trust_with(store, &pkg.manifest, &signature, m.shared.project_keys())?;
    let (file_sha256, file_len) =
        sha256_file(path).map_err(|e| bad_file(format!("cannot read the package: {e}")))?;
    if file_len > MAX_PACKAGE_BYTES as u64 {
        return Err(pkg_err(package::PackageError::TooBig));
    }
    let manifest = pkg.manifest;
    name_free(m, &manifest)?;

    let old = installed_asks(store, code, &manifest.id)?;
    let wide = widening(old.as_ref(), &manifest);
    let has = |p| manifest.permissions.iter().any(|(q, _)| *q == p);
    let position_and_network = has(Permission::Position) && has(Permission::Network);

    let now = m.shared.time.now();
    let offer = InstallOffer {
        token: token(),
        manifest,
        signature,
        trust,
        new_permissions: wide.permissions,
        new_hosts: wide.hosts,
        memory_raised_from_bytes: wide.memory_from,
        storage_raised_from_bytes: wide.storage_from,
        position_and_network,
    };
    let held = Held {
        token: offer.token,
        path: path.to_path_buf(),
        file_sha256,
        file_len,
        manifest_sha256: sha256_of(&pkg.manifest_bytes),
        at: now,
        offer: offer.clone(),
    };
    let mut q = lock(&m.shared.offers);
    prune(&mut q, now);
    while q.len() >= MAX_OFFERS {
        q.pop_front();
    }
    q.push_back(held);
    Ok(offer)
}

/// A name belongs to the plugin installed under it: another id cannot take
/// it, or a person could not tell them apart.
fn name_free(m: &PluginManager, manifest: &Manifest) -> Result<()> {
    let wanted = package::folded_name(&manifest.name);
    match list(m)
        .into_iter()
        .find(|p| p.id != manifest.id && package::folded_name(&p.name) == wanted)
    {
        Some(p) => Err(invalid(format!(
            "You already have a plugin called {}.",
            p.name
        ))),
        None => Ok(()),
    }
}

/// Copy `from` to `to`, hashing what is written. Returns the hash and size.
fn copy_hashed(from: &Path, to: &Path) -> std::io::Result<([u8; 32], u64)> {
    let mut src = fs::File::open(from)?;
    let mut dst = fs::File::create(to)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut n = 0u64;
    loop {
        let k = src.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        dst.write_all(&buf[..k])?;
        n += k as u64;
        if n > MAX_PACKAGE_BYTES as u64 {
            return Err(std::io::Error::other("the package is too large"));
        }
    }
    dst.sync_all()?;
    Ok((h.finalize().into(), n))
}

fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = fs::File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

pub(crate) fn install(
    m: &PluginManager,
    token: u64,
    turn_on: bool,
    accept_new_key: bool,
) -> Result<()> {
    let (store, code) = files(m)?;
    let _one_at_a_time = lock(&m.shared.install_lock);
    let held = {
        let mut q = lock(&m.shared.offers);
        prune(&mut q, m.shared.time.now());
        let i = q.iter().position(|h| h.token == token);
        i.and_then(|i| q.remove(i))
            .ok_or_else(|| invalid("This install ran out of time. Choose the file again."))?
    };
    let id = held.offer.manifest.id.clone();
    if !valid_folder_id(&id) {
        return Err(invalid("the plugin id cannot be used"));
    }

    // Things may have changed since the offer: look again.
    name_free(m, &held.offer.manifest)?;
    let trust = package::trust_with(
        store,
        &held.offer.manifest,
        &held.offer.signature,
        m.shared.project_keys(),
    )?;
    if trust != held.offer.trust {
        return Err(invalid(
            "The installed plugins changed. Choose the file again.",
        ));
    }
    match trust {
        Trust::Downgrade => {
            return Err(invalid("This version is not newer than the one you have."));
        }
        Trust::DifferentKey if !accept_new_key => {
            return Err(invalid(
                "This is signed by a different author than the version you have.",
            ));
        }
        _ => {}
    }

    // What is new was worked out against what was installed then. If that
    // changed since (another version went in), the person has not seen what
    // this update adds now: ask again.
    let wide = widening(
        installed_asks(store, code, &id)?.as_ref(),
        &held.offer.manifest,
    );
    let offered = Widening {
        permissions: held.offer.new_permissions.clone(),
        hosts: held.offer.new_hosts.clone(),
        memory_from: held.offer.memory_raised_from_bytes,
        storage_from: held.offer.storage_raised_from_bytes,
    };
    if wide != offered {
        return Err(invalid(
            "The installed plugins changed. Choose the file again.",
        ));
    }

    let dir = code.folder(&id).map_err(|e| invalid(e.to_string()))?;
    fs::create_dir_all(dir.join("data")).map_err(|e| bad_file(format!("cannot make {id}: {e}")))?;
    let clean = |dir: &Path| {
        for n in [PACKAGE, MANIFEST, WASM] {
            let _ = fs::remove_file(dir.join(format!("{n}{NEW}")));
        }
    };
    // Whatever an earlier try left.
    clean(&dir);
    let fresh = store.get(&id)?.is_none();
    let undo = |dir: &Path| {
        clean(dir);
        if fresh {
            let _ = fs::remove_dir_all(dir);
        }
    };

    // The private copy, hashed as it is written.
    let copy = dir.join(format!("{PACKAGE}{NEW}"));
    let (got, len) = copy_hashed(&held.path, &copy).map_err(|e| {
        undo(&dir);
        bad_file(format!("cannot copy the package: {e}"))
    })?;
    if got != held.file_sha256 || len != held.file_len {
        undo(&dir);
        return Err(bad_file(
            "The file changed after you chose it. Choose it again.",
        ));
    }
    // Everything is checked again on the copy.
    let pkg = open_package_file(&copy).map_err(|e| {
        undo(&dir);
        pkg_err(e)
    })?;
    let sig = verify_for(m, &pkg).map_err(|e| {
        undo(&dir);
        pkg_err(e)
    })?;
    if sha256_of(&pkg.manifest_bytes) != held.manifest_sha256 || sig != held.offer.signature {
        undo(&dir);
        return Err(bad_file(
            "The file changed after you chose it. Choose it again.",
        ));
    }
    let wasm = pkg
        .files
        .get(WASM)
        .ok_or_else(|| bad_file("the package has no plugin.wasm"))?;
    let step = (|| -> std::io::Result<()> {
        write_new(&dir.join(format!("{WASM}{NEW}")), wasm)?;
        write_new(&dir.join(format!("{MANIFEST}{NEW}")), &pkg.manifest_bytes)
    })();
    if let Err(e) = step {
        undo(&dir);
        return Err(bad_file(format!("cannot write the plugin files: {e}")));
    }

    // The record. Writing it is the commit.
    let man = &pkg.manifest;
    let old = store.get(&id)?;
    let granted: Vec<Permission> = man.permissions.iter().map(|(p, _)| *p).collect();
    let mut row = InstalledPlugin {
        id: id.clone(),
        version: man.version.to_string(),
        sha256: sha256_of(wasm),
        key: match sig {
            Signature::Signed { key } => Some(key),
            Signature::Unsigned => None,
        },
        source: InstallSource::File,
        on: turn_on,
        revoked: Vec::new(),
        granted,
        memory_bytes: man.memory_bytes,
        storage_bytes: man.storage_bytes,
        licence: man.licence.clone(),
        host: host_kind(&man.licence),
        notices_muted: false,
    };
    if let Some(o) = &old {
        // What the user chose stays, where it still applies.
        row.revoked = o
            .revoked
            .iter()
            .copied()
            .filter(|p| row.granted.contains(p))
            .collect();
        row.notices_muted = o.notices_muted;
    }
    if let Err(e) = store.upsert(&row) {
        undo(&dir);
        return Err(e);
    }
    if let Signature::Signed { key } = sig
        && let Err(e) = store.set_trusted_key(&id, key)
    {
        eprintln!("dhruva: plugin {id}: cannot remember its author key: {e}");
    }
    // Move the files into place. A failure here is finished at the next
    // load (`recover`); the record already says what is installed.
    code.recover(&id);
    if dir.join(format!("{WASM}{NEW}")).exists() {
        eprintln!("dhruva: plugin {id}: files not yet moved into place; will finish at load");
    }
    if !m.reload(&id) {
        return Err(invalid(
            "Installed, but plugins are busy. Restart Dhruva to start it.",
        ));
    }
    Ok(())
}

pub(crate) fn remove(m: &PluginManager, id: &str) -> Result<()> {
    let (store, code) = files(m)?;
    let _one_at_a_time = lock(&m.shared.install_lock);
    if !valid_folder_id(id) {
        return Err(EngineError::NotFound);
    }
    if store.get(id)?.is_none() {
        return Err(EngineError::NotFound);
    }
    store.remove(id)?;
    m.forget(id);
    let dir = code.folder(id).map_err(|e| invalid(e.to_string()))?;
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(bad_file(format!("cannot delete the plugin's files: {e}"))),
    }
}

pub(crate) fn set_on(m: &PluginManager, id: &str, on: bool) -> Result<()> {
    let (store, _) = files(m)?;
    let mut row = store.get(id)?.ok_or(EngineError::NotFound)?;
    if on {
        if m.turn_on(id) {
            return Ok(());
        }
        return Err(invalid("plugins are busy"));
    }
    row.on = false;
    store.upsert(&row)?;
    if m.turn_off(id) {
        Ok(())
    } else {
        Err(invalid("plugins are busy"))
    }
}

pub(crate) fn set_master(m: &PluginManager, on: bool) {
    if let Some(store) = m.store() {
        if let Err(e) = store.set_master_on(on) {
            eprintln!("dhruva: cannot save the plugins switch: {e}");
            return;
        }
        m.set_master(on);
    }
}

pub(crate) fn revoke(m: &PluginManager, id: &str, p: Permission, revoked: bool) -> Result<()> {
    let (store, _) = files(m)?;
    let mut row = store.get(id)?.ok_or(EngineError::NotFound)?;
    if !row.granted.contains(&p) {
        return Err(invalid("this plugin never had that permission"));
    }
    row.revoked.retain(|q| *q != p);
    if revoked {
        row.revoked.push(p);
    }
    store.upsert(&row)?;
    m.sync();
    Ok(())
}

pub(crate) fn clear_compiled(m: &PluginManager) {
    if let Some(f) = &m.shared.files {
        super::PluginCode::clear_compiled(f.as_ref());
    }
}

/// What a plugin's data folder counts for against its quota: the very rule
/// the quota keeps (bytes and 4 KiB for each file, links not followed,
/// bounded so a million files cannot stall the screen), so the number on the
/// screen is the number the plugin is held to.
fn folder_bytes(dir: &Path) -> u64 {
    super::services::scan_folder(dir, super::services::SCAN_MAX_ENTRIES, 16).bytes
}

impl InstallOffer {
    /// The signing key as 8 groups of 4 hex digits, for the install screen
    /// (the same text Settings → Plugins shows later); `None` if unsigned.
    pub fn key_fingerprint(&self) -> Option<String> {
        match &self.signature {
            Signature::Signed { key } => Some(fingerprint(key)),
            Signature::Unsigned => None,
        }
    }
}

fn fingerprint(key: &[u8; 32]) -> String {
    let d = Sha256::digest(key);
    d[..16]
        .chunks(2)
        .map(|c| format!("{:02x}{:02x}", c[0], c[1]))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn list(m: &PluginManager) -> Vec<PluginInfo> {
    let (Some(store), Some(code)) = (m.store(), m.shared.files.as_ref()) else {
        return Vec::new();
    };
    let states = m.states();
    let mut out = Vec::new();
    for row in store.list() {
        let dir = code.folder(&row.id).ok();
        let manifest = dir
            .as_ref()
            .and_then(|d| fs::read(d.join(MANIFEST)).ok())
            .and_then(|b| read_manifest(&b).ok());
        let on = |p: &Permission| row.granted.contains(p) && !row.revoked.contains(p);
        let permissions = match &manifest {
            Some(mf) => mf
                .permissions
                .iter()
                .map(|(p, why)| (*p, why.clone(), on(p)))
                .collect(),
            None => row
                .granted
                .iter()
                .map(|p| (*p, String::new(), on(p)))
                .collect(),
        };
        let memory_bytes = m
            .host_memory(row.host)
            .and_then(|hm| {
                hm.per_plugin
                    .iter()
                    .find(|(i, _)| *i == row.id)
                    .map(|(_, b)| *b)
            })
            .unwrap_or(0);
        out.push(PluginInfo {
            name: manifest
                .as_ref()
                .map_or_else(|| row.id.clone(), |mf| mf.name.clone()),
            icon: manifest.as_ref().and_then(|mf| mf.icon.clone()),
            author: manifest
                .as_ref()
                .map_or_else(String::new, |mf| mf.author.clone()),
            state: states
                .iter()
                .find(|(i, _)| *i == row.id)
                .map_or(PluginState::Off, |(_, s)| s.clone()),
            signed: row.key.is_some(),
            key_fingerprint: row.key.as_ref().map(fingerprint),
            permissions,
            memory_bytes,
            storage_used_bytes: dir.map_or(0, |d| folder_bytes(&d.join("data"))),
            storage_bytes: row.storage_bytes,
            built_in: false,
            host: row.host,
            notices_muted: row.notices_muted,
            licence: row.licence,
            version: row.version,
            id: row.id,
        });
    }
    out
}
