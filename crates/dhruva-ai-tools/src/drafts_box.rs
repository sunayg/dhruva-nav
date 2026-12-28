// SPDX-License-Identifier: GPL-3.0-or-later

//! Proposals waiting for a person, one file each, in the MCP server's own
//! folder: `drafts/<app id>/<id>.json` waits and `<id>.end.json` says how it
//! ended. Dhruva reads them as untrusted text. Nothing here can approve one.
//!
//! A waiting file is signed with the key's hash. That catches a file changed
//! by hand or copied from another app, not a program that can read the key.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, TimeDelta, Utc};
use hmac::{Hmac, Mac};
use rustix::fs::{FlockOperation, OFlags, flock};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use uuid::Uuid;

use crate::gate::{
    GateError, hex, is_key_hash, lock_file, make_private_folder, open_lock_file, replace_file,
    unhex,
};
use crate::live::words::{CANT_TELL_DOWNLOAD, CANT_TELL_MARKS, CANT_TELL_ROUTE, TOO_MANY};
/// Why [`DraftBox::read`] refuses a draft that is only too old, and one that
/// has ended. The first ends as [`DraftState::Expired`], the second has its
/// end already; every other reason ends as [`DraftState::Refused`].
pub use crate::live::words::{ENDED, EXPIRED};

const FOLDER: &str = "drafts";
const LOCK_FILE: &str = ".lock";
const DOMAIN: &[u8] = b"dhruva-ai-draft-1";
const VERSION: u32 = 1;
const MAX_WAITING: usize = 20;
const MAX_LISTED: usize = 40;
/// How many waiting files `put` looks through.
const MAX_SCANNED: usize = 200;
const ENDS_KEPT: usize = 50;
/// How many old drafts one `put` ends.
const EXPIRED_AT_ONCE: usize = 5;
const MAX_BYTES: usize = 256 * 1024;
const MAX_END_BYTES: usize = 64 * 1024;
const MAX_NOTE_CHARS: usize = 300;
const MAX_WHY_CHARS: usize = 300;
const MAX_WHAT_NAME_CHARS: usize = 60;
const MAX_NAME_BYTES: usize = 4 * MAX_WHAT_NAME_CHARS;
const MAX_SAVED: usize = 500;
/// As the engine's limits of a plugin's tool.
const MAX_PLUGIN_ID_BYTES: usize = 128;
const MAX_TOOL_BYTES: usize = 64;
const MAX_ARGS_BYTES: usize = 8 * 1024;
const LIFE: TimeDelta = TimeDelta::hours(24);
const FOLLOW_LIFE: TimeDelta = TimeDelta::minutes(15);
/// How far ahead of the clock a draft may be dated.
const AHEAD: TimeDelta = TimeDelta::seconds(60);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxPoint {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Proposal {
    Route {
        name: String,
        points: Vec<BoxPoint>,
    },
    Marks {
        marks: Vec<BoxPoint>,
    },
    Follow {
        route: Uuid,
    },
    /// Run a plugin's tool that uses the internet, after a person's yes.
    PluginRun {
        plugin: String,
        tool: String,
        args: serde_json::Value,
    },
}

/// A draft fit to be shown to a person.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub id: Uuid,
    pub made: DateTime<Utc>,
    pub proposal: Proposal,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftState {
    Waiting,
    Approved,
    Dismissed,
    Expired,
    RouteChanged,
    RouteStarted,
    Refused,
    /// Dhruva stopped while a person was approving it: it may be saved.
    CantTell,
}

/// What an app is told about one of its drafts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftLine {
    pub id: Uuid,
    pub made: Option<DateTime<Utc>>,
    pub what: String,
    pub state: DraftState,
    pub saved: Vec<Uuid>,
    pub why: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum BoxError {
    #[error("{}", TOO_MANY)]
    TooMany,
    #[error("{0}")]
    Bad(String),
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// The text that is signed.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    v: u32,
    id: Uuid,
    made: DateTime<Utc>,
    proposal: Proposal,
    note: Option<String>,
}

/// The waiting file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signed {
    body: String,
    mac: String,
}

/// The file of an ended draft.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ended {
    v: u32,
    id: Uuid,
    made: Option<DateTime<Utc>>,
    what: String,
    state: DraftState,
    saved: Vec<Uuid>,
    why: Option<String>,
}

enum Found {
    Good(Waiting),
    Old(Waiting),
    Bad(&'static str),
}

/// One app's drafts.
pub struct DraftBox {
    /// `own_dir/drafts`: its lock is shared by all the apps.
    all: PathBuf,
    folder: PathBuf,
}

impl DraftBox {
    pub fn at(own_dir: &Path, app: Uuid) -> DraftBox {
        let all = own_dir.join(FOLDER);
        DraftBox {
            folder: all.join(app.to_string()),
            all,
        }
    }

    /// Leave a proposal waiting. The same proposal and note as one that
    /// already waits is that draft.
    pub fn put(
        &self,
        key_sha256: &str,
        p: &Proposal,
        note: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Uuid, BoxError> {
        let bad = |why: &str| BoxError::Bad(why.to_string());
        if !is_key_hash(key_sha256) {
            return Err(bad("That is not a key hash."));
        }
        check(p, note).map_err(bad)?;
        // As it will be read back: a number can lose its last digit on the way.
        let text = serde_json::to_string(p).map_err(io::Error::from)?;
        let p: Proposal = serde_json::from_str(&text).map_err(io::Error::from)?;

        make_private_folder(&self.folder)?;
        // Held over the count and the write, so two servers can't pass 20.
        let _lock = lock(&self.all)?;
        self.sweep();
        let mut count = 0;
        let mut expired = 0;
        for id in self.ids(MAX_SCANNED) {
            match self.look(id, key_sha256, now) {
                Found::Good(w) if w.proposal == p && w.note.as_deref() == note => return Ok(id),
                // Not waiting for a person any more: not counted, and never
                // said to have expired.
                _ if self.is_marked(id) => {}
                Found::Good(_) => count += 1,
                Found::Old(_) if expired < EXPIRED_AT_ONCE => {
                    expired += 1;
                    self.write_end(id, DraftState::Expired, &[], None)?;
                }
                Found::Old(_) | Found::Bad(_) => {}
            }
        }
        if count >= MAX_WAITING {
            return Err(BoxError::TooMany);
        }
        let id = Uuid::new_v4();
        let body = serde_json::to_string(&Body {
            v: VERSION,
            id,
            made: now,
            proposal: p,
            note: note.map(str::to_string),
        })
        .map_err(io::Error::from)?;
        let mac = hex(&mac(key_sha256, &body).finalize().into_bytes());
        let bytes = serde_json::to_vec(&Signed { body, mac }).map_err(io::Error::from)?;
        if bytes.len() > MAX_BYTES {
            return Err(bad("The proposal is too big."));
        }
        self.write(&self.waiting_path(id), &bytes)?;
        Ok(id)
    }

    /// The waiting draft `id`, or why it is refused.
    pub fn read(&self, id: Uuid, key_sha256: &str, now: DateTime<Utc>) -> Result<Waiting, String> {
        if self.has_ended(id) {
            return Err(ENDED.to_string());
        }
        if let Some(why) = self.cant_tell(id) {
            return Err(why.to_string());
        }
        match self.look(id, key_sha256, now) {
            Found::Good(waiting) => Ok(waiting),
            Found::Old(_) => Err(EXPIRED.to_string()),
            Found::Bad(why) => Err(why.to_string()),
        }
    }

    /// When the waiting draft `id` was made.
    pub fn made(&self, id: Uuid, key_sha256: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self.look(id, key_sha256, now) {
            Found::Good(w) | Found::Old(w) => Some(w.made),
            Found::Bad(_) => None,
        }
    }

    /// When the draft `id` was made, if it is one that ends when Dhruva is
    /// closed: to follow a route, or a plugin's download.
    pub fn made_to_be_asked(
        &self,
        id: Uuid,
        key_sha256: &str,
        now: DateTime<Utc>,
    ) -> Option<DateTime<Utc>> {
        let (Found::Good(w) | Found::Old(w)) = self.look(id, key_sha256, now) else {
            return None;
        };
        matches!(
            w.proposal,
            Proposal::Follow { .. } | Proposal::PluginRun { .. }
        )
        .then_some(w.made)
    }

    /// Keep the name of the route the draft `id` is to follow, for the app's
    /// list: the proposal holds its id alone. Dhruva knows the name. The
    /// first one stays.
    pub fn name_route(&self, id: Uuid, name: &str) -> io::Result<()> {
        let path = self.name_path(id);
        if fs::symlink_metadata(&path).is_ok() || !self.is_waiting(id) {
            return Ok(());
        }
        self.write(&path, plain_name(name).as_bytes())
    }

    /// The drafts that wait, by file name only: none of them is opened.
    pub fn waiting(&self) -> Vec<Uuid> {
        self.ids(MAX_LISTED)
    }

    /// Whether the draft `id` still waits: its file is there with no end.
    pub fn is_waiting(&self, id: Uuid) -> bool {
        match fs::symlink_metadata(self.waiting_path(id)) {
            Ok(_) => !self.has_ended(id),
            Err(e) => e.kind() != io::ErrorKind::NotFound,
        }
    }

    /// A person said yes and the draft is about to be applied: write that to
    /// disk, so that a kill in between does not offer it again. Takes no
    /// lock. [`DraftBox::end`] takes the mark away.
    pub fn mark_approving(&self, id: Uuid) -> io::Result<()> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(OFlags::NOFOLLOW.bits() as i32)
            .open(self.mark_path(id))?;
        file.sync_all()?;
        File::open(&self.folder)?.sync_all()
    }

    /// The approve failed: the draft waits again.
    pub fn unmark_approving(&self, id: Uuid) -> io::Result<()> {
        match fs::remove_file(self.mark_path(id)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// What to say of a draft that was being approved and has no end.
    pub fn cant_tell(&self, id: Uuid) -> Option<&'static str> {
        if !self.is_marked(id) || self.has_ended(id) {
            return None;
        }
        let proposal = read_private(&self.waiting_path(id), MAX_BYTES)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Signed>(&bytes).ok())
            .and_then(|signed| serde_json::from_str::<Body>(&signed.body).ok())
            .map(|body| body.proposal);
        Some(match proposal {
            Some(Proposal::Marks { .. }) => CANT_TELL_MARKS,
            Some(Proposal::PluginRun { .. }) => CANT_TELL_DOWNLOAD,
            _ => CANT_TELL_ROUTE,
        })
    }

    /// Say how a draft ended. It is not offered again. The first end stays:
    /// only what a person did replaces "too old".
    pub fn end(
        &self,
        id: Uuid,
        state: DraftState,
        saved: &[Uuid],
        why: Option<&str>,
    ) -> io::Result<()> {
        // A removed app's folder is not made again.
        fs::symlink_metadata(&self.folder)?;
        let _lock = lock(&self.all)?;
        self.write_end(id, state, saved, why)
    }

    /// The same, giving up on a busy lock at `until`.
    pub fn end_by(
        &self,
        id: Uuid,
        state: DraftState,
        saved: &[Uuid],
        why: Option<&str>,
        until: Instant,
    ) -> io::Result<()> {
        fs::symlink_metadata(&self.folder)?;
        let _lock = lock_by(&self.all, until)?;
        self.write_end(id, state, saved, why)
    }

    /// Remove a waiting draft as if it had never been made.
    pub fn take_back(&self, id: Uuid) -> io::Result<()> {
        match fs::remove_file(self.waiting_path(id)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let _ = fs::remove_file(self.name_path(id));
        Ok(())
    }

    /// The app's drafts, waiting and ended, newest first.
    pub fn lines(&self, key_sha256: &str, now: DateTime<Utc>) -> Vec<DraftLine> {
        let waiting = self.waiting().into_iter().map(|id| {
            let (state, shown, why) = match self.look(id, key_sha256, now) {
                Found::Good(w) => (DraftState::Waiting, Some(w), None),
                Found::Old(w) => (DraftState::Expired, Some(w), None),
                Found::Bad(why) => (DraftState::Refused, None, Some(why.to_string())),
            };
            let (state, why) = match self.cant_tell(id) {
                Some(why) => (DraftState::CantTell, Some(why.to_string())),
                None => (state, why),
            };
            DraftLine {
                id,
                made: shown.as_ref().map(|w| w.made),
                what: shown.map_or_else(|| "Draft".to_string(), |w| self.what(id, &w.proposal)),
                state,
                saved: Vec::new(),
                why,
            }
        });
        let mut lines: Vec<DraftLine> = waiting.collect();
        let ends = self.ends().into_iter().take(ENDS_KEPT);
        lines.extend(ends.filter_map(|id| self.ended(id)).map(|end| DraftLine {
            id: end.id,
            made: end.made,
            what: end.what,
            state: end.state,
            saved: end.saved,
            why: end.why,
        }));
        lines.sort_by(|a, b| b.made.cmp(&a.made).then(a.id.cmp(&b.id)));
        lines
    }

    fn waiting_path(&self, id: Uuid) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }

    fn end_path(&self, id: Uuid) -> PathBuf {
        self.folder.join(format!("{id}.end.json"))
    }

    fn name_path(&self, id: Uuid) -> PathBuf {
        self.folder.join(format!("{id}.route"))
    }

    /// One line that says what the draft `id` holds.
    fn what(&self, id: Uuid, proposal: &Proposal) -> String {
        let named = matches!(proposal, Proposal::Follow { .. })
            .then(|| read_private(&self.name_path(id), MAX_NAME_BYTES).ok())
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok());
        match named {
            Some(name) => format!("Follow the saved route “{}”", plain_name(&name)),
            None => what(proposal),
        }
    }

    fn mark_path(&self, id: Uuid) -> PathBuf {
        self.folder.join(format!("{id}.approving"))
    }

    fn is_marked(&self, id: Uuid) -> bool {
        fs::symlink_metadata(self.mark_path(id)).is_ok()
    }

    fn has_ended(&self, id: Uuid) -> bool {
        fs::symlink_metadata(self.end_path(id)).is_ok()
    }

    /// Up to `most` waiting ids.
    fn ids(&self, most: usize) -> Vec<Uuid> {
        let mut ids: Vec<Uuid> = names(&self.folder)
            .filter_map(|name| id_of(name.strip_suffix(".json")?))
            .collect();
        ids.sort_unstable();
        ids.into_iter()
            .filter(|id| !self.has_ended(*id))
            .take(most)
            .collect()
    }

    /// The ids of the ended drafts, the latest to end first.
    fn ends(&self) -> Vec<Uuid> {
        let mut ends: Vec<(SystemTime, Uuid)> = names(&self.folder)
            .filter_map(|name| id_of(name.strip_suffix(".end.json")?))
            .filter_map(|id| {
                let meta = fs::symlink_metadata(self.end_path(id)).ok()?;
                Some((meta.modified().ok()?, id))
            })
            .collect();
        ends.sort_unstable_by(|a, b| b.cmp(a));
        ends.into_iter().map(|(_, id)| id).collect()
    }

    fn ended(&self, id: Uuid) -> Option<Ended> {
        let bytes = read_private(&self.end_path(id), MAX_END_BYTES).ok()?;
        let end: Ended = serde_json::from_slice(&bytes).ok()?;
        (end.v == VERSION && end.id == id).then_some(end)
    }

    /// Read and check one waiting file.
    fn look(&self, id: Uuid, key_sha256: &str, now: DateTime<Utc>) -> Found {
        let bytes = match read_private(&self.waiting_path(id), MAX_BYTES) {
            Ok(bytes) => bytes,
            Err(why) => return Found::Bad(why),
        };
        let damaged = Found::Bad("The file is damaged.");
        let Ok(signed) = serde_json::from_slice::<Signed>(&bytes) else {
            return damaged;
        };
        let right = unhex(&signed.mac)
            .is_some_and(|theirs| mac(key_sha256, &signed.body).verify_slice(&theirs).is_ok());
        if !right {
            return Found::Bad("The file was changed, or belongs to another app.");
        }
        let Ok(body) = serde_json::from_str::<Body>(&signed.body) else {
            return damaged;
        };
        if body.v != VERSION {
            return damaged;
        }
        if body.id != id {
            return Found::Bad("The file's name does not match what is in it.");
        }
        if let Err(why) = check(&body.proposal, body.note.as_deref()) {
            return Found::Bad(why);
        }
        let age = now.signed_duration_since(body.made);
        if age < -AHEAD {
            return Found::Bad("It is dated ahead of the clock.");
        }
        let life = match body.proposal {
            Proposal::Follow { .. } | Proposal::PluginRun { .. } => FOLLOW_LIFE,
            _ => LIFE,
        };
        let waiting = Waiting {
            id,
            made: body.made,
            proposal: body.proposal,
            note: body.note,
        };
        if age > life {
            Found::Old(waiting)
        } else {
            Found::Good(waiting)
        }
    }

    /// Under the lock: write how `id` ended, then take the waiting file away.
    fn write_end(
        &self,
        id: Uuid,
        state: DraftState,
        saved: &[Uuid],
        why: Option<&str>,
    ) -> io::Result<()> {
        let old = self.ended(id);
        if let Some(old) = &old {
            let acted = matches!(state, DraftState::Approved | DraftState::RouteStarted);
            let replaced = matches!(old.state, DraftState::Expired | DraftState::CantTell);
            if !(replaced && acted) {
                self.unmark_approving(id)?;
                return self.take_back(id);
            }
        }
        // What it was, for the app to recognise. The signature can't be
        // checked here, so nothing is copied from a refused file.
        let was = (state != DraftState::Refused).then(|| {
            read_private(&self.waiting_path(id), MAX_BYTES)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Signed>(&bytes).ok())
                .and_then(|signed| serde_json::from_str::<Body>(&signed.body).ok())
                .map(|body| (Some(body.made), self.what(id, &body.proposal)))
                .or_else(|| old.map(|end| (end.made, end.what)))
        });
        let was = was.flatten();
        let (made, what) = was.unwrap_or_else(|| (None, "Draft".to_string()));
        let end = Ended {
            v: VERSION,
            id,
            made,
            what,
            state,
            saved: saved.iter().take(MAX_SAVED).copied().collect(),
            why: why.map(|why| why.chars().take(MAX_WHY_CHARS).collect()),
        };
        self.write(&self.end_path(id), &serde_json::to_vec(&end)?)?;
        self.take_back(id)?;
        self.unmark_approving(id)?;
        for old in self.ends().into_iter().skip(ENDS_KEPT) {
            // The marker goes only once the waiting file has, or that draft
            // would be offered again.
            if old != id && self.take_back(old).is_ok() {
                let _ = fs::remove_file(self.end_path(old));
            }
        }
        Ok(())
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let temp = self.folder.join(format!(".{}.tmp", Uuid::new_v4()));
        replace_file(&temp, path, bytes)
    }

    /// Under the lock, so nothing is being written: clear away what a killed
    /// writer left, and waiting files that have ended.
    fn sweep(&self) {
        for name in names(&self.folder) {
            let ended = name
                .strip_suffix(".json")
                .and_then(id_of)
                .is_some_and(|id| self.has_ended(id));
            // A mark or a name whose draft has ended, or is gone, says nothing.
            let stale = name
                .strip_suffix(".approving")
                .or_else(|| name.strip_suffix(".route"))
                .and_then(id_of)
                .is_some_and(|id| !self.is_waiting(id));
            if ended || stale || (name.starts_with('.') && name.ends_with(".tmp")) {
                let _ = fs::remove_file(self.folder.join(name));
            }
        }
    }
}

/// The apps that have a folder of drafts.
pub fn apps_with_drafts(own_dir: &Path) -> Vec<Uuid> {
    let all = own_dir.join(FOLDER);
    names(&all)
        .filter_map(|name| id_of(&name))
        .filter(|id| fs::symlink_metadata(all.join(id.to_string())).is_ok_and(|m| m.is_dir()))
        .collect()
}

/// Delete an app's drafts, when it is removed.
pub fn remove_box(own_dir: &Path, app: Uuid) -> io::Result<()> {
    let drafts = DraftBox::at(own_dir, app);
    if fs::symlink_metadata(&drafts.folder).is_err() {
        return Ok(());
    }
    // As for a write, or one under way would put a file back.
    let _lock = lock(&drafts.all)?;
    match fs::remove_dir_all(&drafts.folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A lock someone else holds too long is [`io::ErrorKind::WouldBlock`].
fn lock(folder: &Path) -> io::Result<File> {
    lock_file(&folder.join(LOCK_FILE)).map_err(|e| match e {
        GateError::Io(e) => e,
        e @ GateError::InUse => io::Error::new(io::ErrorKind::WouldBlock, e.to_string()),
        e => io::Error::other(e.to_string()),
    })
}

fn lock_by(folder: &Path, until: Instant) -> io::Result<File> {
    let file = open_lock_file(&folder.join(LOCK_FILE))?;
    loop {
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(file),
            Err(Errno::WOULDBLOCK) if Instant::now() < until => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
}

/// The names in `folder` that are text. A missing folder has none.
fn names(folder: &Path) -> impl Iterator<Item = String> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
}

/// An id written the one way this file writes it.
fn id_of(text: &str) -> Option<Uuid> {
    let id = Uuid::try_parse(text).ok()?;
    (id.to_string() == text).then_some(id)
}

/// A plain private file of this user, of at most `most` bytes.
fn read_private(path: &Path, most: usize) -> Result<Vec<u8>, &'static str> {
    const NOT_PLAIN: &str = "It is not a plain file.";
    const UNREADABLE: &str = "The file can't be read.";
    // Not following a link, and not waiting on a pipe put there.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path)
        .map_err(|e| match e.raw_os_error() {
            Some(code) if code == Errno::LOOP.raw_os_error() => NOT_PLAIN,
            _ => UNREADABLE,
        })?;
    let meta = file.metadata().map_err(|_| UNREADABLE)?;
    if !meta.is_file() {
        return Err(NOT_PLAIN);
    }
    if meta.mode() & 0o077 != 0 || meta.uid() != rustix::process::getuid().as_raw() {
        return Err("Others can read or change the file.");
    }
    let mut bytes = Vec::new();
    file.take(most as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() > most {
        return Err("The file is too big.");
    }
    Ok(bytes)
}

/// The limits on what may be proposed.
fn check(proposal: &Proposal, note: Option<&str>) -> Result<(), &'static str> {
    let points = match proposal {
        Proposal::Route { points, .. } if !(2..=500).contains(&points.len()) => {
            return Err("A route takes 2 to 500 points.");
        }
        Proposal::Marks { marks } if !(1..=200).contains(&marks.len()) => {
            return Err("A draft takes 1 to 200 marks.");
        }
        Proposal::Route { points, .. } => points.as_slice(),
        Proposal::Marks { marks } => marks.as_slice(),
        Proposal::Follow { .. } => &[],
        Proposal::PluginRun { plugin, tool, args } => {
            if plugin.is_empty() || plugin.len() > MAX_PLUGIN_ID_BYTES {
                return Err("That is not a plugin.");
            }
            if tool.is_empty() || tool.len() > MAX_TOOL_BYTES {
                return Err("That is not a tool.");
            }
            if !args.is_object() || args.to_string().len() > MAX_ARGS_BYTES {
                return Err("The arguments are not an object of at most 8 KiB.");
            }
            &[]
        }
    };
    let on_earth =
        |p: &BoxPoint| (-90.0..=90.0).contains(&p.lat_deg) && (-180.0..=180.0).contains(&p.lon_deg);
    if !points.iter().all(on_earth) {
        return Err("A position is not on the Earth.");
    }
    if note.is_some_and(|note| note.chars().count() > MAX_NOTE_CHARS) {
        return Err("The note is over 300 characters.");
    }
    Ok(())
}

/// A name as a draft's line shows it: one line, cut.
fn plain_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(MAX_WHAT_NAME_CHARS)
        .collect()
}

/// One line that says what a draft holds.
fn what(proposal: &Proposal) -> String {
    match proposal {
        Proposal::Route { name, points } => {
            format!("Route “{}” ({} points)", plain_name(name), points.len())
        }
        Proposal::Marks { marks } if marks.len() == 1 => "1 mark".to_string(),
        Proposal::Marks { marks } => format!("{} marks", marks.len()),
        Proposal::Follow { .. } => "Follow a saved route".to_string(),
        Proposal::PluginRun { .. } => "Download by a plugin".to_string(),
    }
}

fn mac(key_sha256: &str, body: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key_sha256.as_bytes())
        .expect("HMAC takes a key of any length");
    mac.update(DOMAIN);
    mac.update(body.as_bytes());
    mac
}
