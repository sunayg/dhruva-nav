// SPDX-License-Identifier: GPL-3.0-or-later

//! AI apps on other devices, over the person's own VPN: the keys Dhruva makes
//! for them, the switch, and what the server says of itself. In doubt, off.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rustix::fs::{FlockOperation, OFlags, flock};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::gate::{
    AppGrant, GateError, Grants, Via, hex, is_private, lock_file, make_private_folder, replace_file,
};

/// Crockford's base32: no I, L, O or U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// 28 characters of 5 bits: 140 random bits.
const KEY_CHARS: usize = 28;
/// Put before the key when hashed, so the hash of a key for another device
/// can never match that of a key made on this computer.
const HASH_PREFIX: &[u8] = b"dhruva-vpn-key:";

const SWITCH_FILE: &str = "vpn.json";
const SWITCH_TEMP_FILE: &str = "vpn.json.tmp";
const SWITCH_LOCK_FILE: &str = "vpn.lock";
const SWITCH_VERSION: u32 = 1;
const MAX_SWITCH_BYTES: usize = 4096;

/// The server's status, in its own folder.
pub const STATUS_FILE: &str = "vpn-status.json";
/// A running server holds this locked, in its own folder.
pub const SERVE_LOCK_FILE: &str = "serve.lock";
const STATUS_VERSION: u32 = 1;
const MAX_STATUS_BYTES: usize = 32 * 1024;

/// The key of an AI app on another device. A person types it there, so it is
/// short. Shown once: only [`VpnKey::sha256`] is kept.
pub struct VpnKey([u8; KEY_CHARS]);

impl fmt::Debug for VpnKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VpnKey(..)")
    }
}

impl VpnKey {
    pub fn make() -> Result<VpnKey, GateError> {
        let mut bytes = [0; KEY_CHARS];
        getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
        // 256 is a multiple of 32: every character is as likely.
        Ok(VpnKey(bytes.map(|b| ALPHABET[usize::from(b % 32)])))
    }

    /// The key typed as `text`, or `None`. Case, spaces and dashes don't
    /// matter; `o` is read as `0`, `i` and `l` as `1`.
    pub fn parse(text: &str) -> Option<VpnKey> {
        let mut key = [0; KEY_CHARS];
        let mut n = 0;
        for c in text.chars() {
            if c == '-' || c.is_ascii_whitespace() {
                continue;
            }
            let c = match u8::try_from(c).ok()?.to_ascii_uppercase() {
                b'O' => b'0',
                b'I' | b'L' => b'1',
                other => other,
            };
            if n == KEY_CHARS || !ALPHABET.contains(&c) {
                return None;
            }
            key[n] = c;
            n += 1;
        }
        (n == KEY_CHARS).then_some(VpnKey(key))
    }

    /// The key in groups of four, to show once.
    pub fn shown(&self) -> String {
        let groups: Vec<String> = self
            .0
            .chunks(4)
            .map(|group| group.iter().map(|&b| char::from(b)).collect())
            .collect();
        groups.join("-")
    }

    /// The hash Dhruva keeps: 64 lowercase hex digits.
    pub fn sha256(&self) -> String {
        let hash = Sha256::new().chain_update(HASH_PREFIX).chain_update(self.0);
        hex(&hash.finalize())
    }
}

/// Whether AI apps on other devices may ask, and over which VPN. Off at first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Switch {
    pub on: bool,
    /// The VPN the person picked, when they had to: its network device and
    /// the address it had. Both must still be so.
    pub device: Option<Found>,
}

#[derive(Serialize, Deserialize)]
struct SwitchFile {
    v: u32,
    on: bool,
    device: Option<Found>,
    /// Off only while the server is replaced: see [`begin_replacing`].
    #[serde(default)]
    replacing: bool,
}

fn switch_file(dhruva_data: &Path) -> Option<SwitchFile> {
    read_private(&dhruva_data.join(SWITCH_FILE), MAX_SWITCH_BYTES)
        .and_then(|bytes| serde_json::from_slice::<SwitchFile>(&bytes).ok())
        .filter(|file| file.v == SWITCH_VERSION)
}

/// The switch in Dhruva's folder. Missing, damaged or open to others: off.
pub fn read_switch(dhruva_data: &Path) -> Switch {
    switch_file(dhruva_data)
        .map(|file| Switch {
            on: file.on,
            device: file.device,
        })
        .unwrap_or_default()
}

/// Who is in now: Dhruva's list, without the apps on other devices while the
/// switch is off.
pub fn apps_in(dhruva_data: &Path) -> Result<Vec<AppGrant>, GateError> {
    let mut apps = Grants::at(dhruva_data).list()?;
    if !read_switch(dhruva_data).on {
        apps.retain(|app| app.via != Via::Vpn);
    }
    Ok(apps)
}

/// Save the switch. Turning off always wins: a switch that can't be written
/// is taken away, and a missing one is off.
pub fn save_switch(dhruva_data: &Path, s: &Switch) -> Result<(), GateError> {
    let written = write_switch(dhruva_data, s);
    if written.is_err() && !s.on && take_switch_away(dhruva_data).is_ok() {
        // Another window may have written it back meanwhile.
        if !read_switch(dhruva_data).on {
            return Ok(());
        }
    }
    written
}

/// Whether the switch is off only for a replacement that has not ended.
pub fn is_replacing(dhruva_data: &Path) -> bool {
    switch_file(dhruva_data).is_some_and(|file| !file.on && file.replacing)
}

/// Turn the switch off, so that the server goes, and note in it that this is
/// for a replacement. False: it is not on.
pub fn begin_replacing(dhruva_data: &Path) -> Result<bool, GateError> {
    change_switch(dhruva_data, true, false)
}

/// Turn the switch on again after [`begin_replacing`]. False: someone else
/// has written it since, and their word stands.
pub fn finish_replacing(dhruva_data: &Path) -> Result<bool, GateError> {
    change_switch(dhruva_data, false, true)
}

/// Turn the switch over for a replacement if it is now `on` and `replacing`,
/// with no write between the look and the change.
fn change_switch(dhruva_data: &Path, on: bool, replacing: bool) -> Result<bool, GateError> {
    make_private_folder(dhruva_data)?;
    let _lock = lock_file(&dhruva_data.join(SWITCH_LOCK_FILE))?;
    let Some(file) = switch_file(dhruva_data).filter(|f| f.on == on && f.replacing == replacing)
    else {
        return Ok(false);
    };
    put_switch(
        dhruva_data,
        &SwitchFile {
            on: !on,
            replacing: !replacing,
            ..file
        },
    )?;
    Ok(true)
}

/// Remove the switch, and see that it stays removed.
fn take_switch_away(dhruva_data: &Path) -> io::Result<()> {
    match fs::remove_file(dhruva_data.join(SWITCH_FILE)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    match File::open(dhruva_data) {
        Ok(folder) => folder.sync_all(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn write_switch(dhruva_data: &Path, s: &Switch) -> Result<(), GateError> {
    let file = SwitchFile {
        v: SWITCH_VERSION,
        on: s.on,
        device: s.device.clone(),
        replacing: false,
    };
    make_private_folder(dhruva_data)?;
    let _lock = lock_file(&dhruva_data.join(SWITCH_LOCK_FILE))?;
    put_switch(dhruva_data, &file)
}

/// Write the file, with [`SWITCH_LOCK_FILE`] held.
fn put_switch(dhruva_data: &Path, file: &SwitchFile) -> Result<(), GateError> {
    let bytes = serde_json::to_vec(file).map_err(io::Error::from)?;
    // Never saved and then read as off.
    if bytes.len() > MAX_SWITCH_BYTES {
        return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
    }
    let temp = dhruva_data.join(SWITCH_TEMP_FILE);
    match fs::remove_file(&temp) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    replace_file(&temp, &dhruva_data.join(SWITCH_FILE), &bytes)?;
    Ok(())
}

/// What the server is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VpnState {
    Off,
    Starting,
    NoVpn,
    /// More than one VPN could be meant: the person picks.
    Choose(Vec<Found>),
    On {
        url: String,
        device: String,
    },
    PortInUse,
    Failed(String),
}

/// A VPN's network device and this computer's address on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub device: String,
    pub address: IpAddr,
}

/// Which build of `dhruvad` the file `program` is, as the server writes it
/// in [`Status::version`]: `version` and a hash of the file, so that another
/// build of one version (a nightly) is told apart. `version` alone when the
/// file can't be read.
pub fn build_id(version: &str, program: &Path) -> String {
    let hash = File::open(program).and_then(|mut file| {
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash)?;
        Ok(hash.finalize())
    });
    match hash {
        Ok(hash) => format!("{version}+{}", hex(&hash[..8])),
        Err(_) => version.to_string(),
    }
}

/// What the server writes about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub v: u32,
    pub version: String,
    pub state: VpnState,
    /// A program on this computer has passed calls on. They were refused.
    pub forwarded: bool,
}

/// The status of the server running on `own_dir`. `None` when no server holds
/// [`SERVE_LOCK_FILE`], or what it wrote can't be trusted.
///
/// To look, this takes the lock shared for a moment. So a server starting up
/// must try again for a little while before it takes "held" to mean that
/// another one runs.
pub fn read_status(own_dir: &Path) -> Option<Status> {
    // Never making the file: only a server does.
    let lock = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(own_dir.join(SERVE_LOCK_FILE))
        .ok()?;
    // Shared, so two that look don't take each other for a server.
    match flock(&lock, FlockOperation::NonBlockingLockShared) {
        Err(Errno::WOULDBLOCK) => {}
        _ => return None,
    }
    let bytes = read_private(&own_dir.join(STATUS_FILE), MAX_STATUS_BYTES)?;
    let status: Status = serde_json::from_slice(&bytes).ok()?;
    (status.v == STATUS_VERSION).then_some(status)
}

/// The bytes of our own file at `path`, at most `max`. `None` for anything
/// else: a link, a pipe, a longer file or one others can reach.
fn read_private(path: &Path, max: usize) -> Option<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || !is_private(&meta) {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= max).then_some(bytes)
}
