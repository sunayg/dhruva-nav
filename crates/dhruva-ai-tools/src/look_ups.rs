// SPDX-License-Identifier: GPL-3.0-or-later

//! The last look-ups of each app, for the person to see: which tool was
//! called, when, and whether the gate let it through. No position and no
//! question is kept. One file for each app, in the MCP server's own folder.

use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use rustix::fs::OFlags;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::gate::{GateError, lock_file, make_private_folder, replace_file};

const FOLDER: &str = "look-ups";
const LOCK_FILE: &str = ".lock";
pub(crate) const KEPT: usize = 50;
/// A tool's name, and the plugin's id for a plugin tool.
const MAX_TOOL_CHARS: usize = 144;
/// A longer file is damaged: 50 entries take far less.
const MAX_BYTES: u64 = 64 * 1024;

/// One call an app made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookUp {
    pub at: DateTime<Utc>,
    pub tool: String,
    pub allowed: bool,
}

fn file(own_dir: &Path, app: Uuid) -> PathBuf {
    own_dir.join(FOLDER).join(format!("{app}.json"))
}

/// The app's look-ups, newest first. A missing or damaged file is an empty
/// list.
pub fn look_ups(own_dir: &Path, app: Uuid) -> Vec<LookUp> {
    read(&file(own_dir, app)).unwrap_or_default()
}

fn read(path: &Path) -> Option<Vec<LookUp>> {
    // Not following a link, and not waiting on a pipe put there.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let mut list: Vec<LookUp> = serde_json::from_slice(&bytes).ok()?;
    list.truncate(KEPT);
    Some(list)
}

fn lock(folder: &Path) -> io::Result<fs::File> {
    lock_file(&folder.join(LOCK_FILE)).map_err(|e| match e {
        GateError::Io(e) => e,
        e => io::Error::other(e.to_string()),
    })
}

/// Put `look_up` at the head of the app's list.
pub fn add_look_up(own_dir: &Path, app: Uuid, look_up: LookUp) -> io::Result<()> {
    add_look_up_if(own_dir, app, look_up, || true)
}

/// The same, if `still_in` says so under the look-ups' lock: an app removed
/// meanwhile gets no file again.
pub fn add_look_up_if(
    own_dir: &Path,
    app: Uuid,
    mut look_up: LookUp,
    still_in: impl FnOnce() -> bool,
) -> io::Result<()> {
    let folder = own_dir.join(FOLDER);
    make_private_folder(&folder)?;
    // Held over the read and the write, so two servers lose nothing.
    let _lock = lock(&folder)?;
    if !still_in() {
        return Ok(());
    }
    if let Some((end, _)) = look_up.tool.char_indices().nth(MAX_TOOL_CHARS) {
        look_up.tool.truncate(end);
    }
    let path = file(own_dir, app);
    let mut list = read(&path).unwrap_or_default();
    list.insert(0, look_up);
    list.truncate(KEPT);
    let bytes = serde_json::to_vec(&list)?;
    let temp = folder.join(format!(".{}.tmp", Uuid::new_v4()));
    replace_file(&temp, &path, &bytes)
}

/// Mark the look-up of `tool` made `at` as one that was not allowed: seen
/// only once it was answered.
pub fn refuse_look_up(own_dir: &Path, app: Uuid, at: DateTime<Utc>, tool: &str) -> io::Result<()> {
    let folder = own_dir.join(FOLDER);
    make_private_folder(&folder)?;
    let _lock = lock(&folder)?;
    let path = file(own_dir, app);
    let mut list = read(&path).unwrap_or_default();
    let Some(one) = list.iter_mut().find(|l| l.at == at && l.tool == tool) else {
        return Ok(());
    };
    one.allowed = false;
    let bytes = serde_json::to_vec(&list)?;
    let temp = folder.join(format!(".{}.tmp", Uuid::new_v4()));
    replace_file(&temp, &path, &bytes)
}

/// Forget the app's look-ups, when it is removed.
pub fn remove_look_ups(own_dir: &Path, app: Uuid) -> io::Result<()> {
    let folder = own_dir.join(FOLDER);
    make_private_folder(&folder)?;
    // As for a write, or one under way would put the file back.
    let _lock = lock(&folder)?;
    match fs::remove_file(file(own_dir, app)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
