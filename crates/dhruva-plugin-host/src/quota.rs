// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The hard storage quota. The engine measures a plugin's folder every few
//! seconds, which is too slow to stop a plugin that writes hundreds of MB in
//! between. So the host keeps its own count of the bytes a plugin may still
//! write, and every WASI 0.2 call that can add bytes or entries to the data
//! folder goes through it first:
//!
//! - `descriptor.write`, `set-size`, and `open-at` (create, truncate);
//! - `write-via-stream` and `append-via-stream`. The output stream is ours:
//!   `write`, `blocking-write-and-flush`, the `zeroes` calls and `splice` all
//!   end in its `write`, which is charged;
//! - `create-directory-at`, `link-at`, `symlink-at`: 4 KiB each ([`ENTRY_BYTES`]),
//!   so a loop that makes empty files or folders ends too.
//!
//! A write over the limit is cut at the limit (the part that fits is
//! written) and the rest is refused with `insufficient-space`: overshoot 0.
//! Writes inside the file's size cost nothing. Truncating, shrinking and
//! unlinking give bytes back, but a name unlinked while another name or an
//! open descriptor still holds the bytes gives nothing until they are gone.
//! A file grows by what the file system says (`fstat`), never by what the
//! plugin says; the count is saturating, so a wrong guess can only refuse
//! too early. A hole counts as bytes (the apparent size), like the engine's
//! scan.

use crate::store::lock;
use std::collections::HashMap;
use std::fs::File as StdFile;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::sync::{Arc, Mutex, Weak};
use wasmtime::StoreContextMut;
use wasmtime::component::{LinkerInstance, Resource};
use wasmtime_wasi::filesystem::{Descriptor, WasiFilesystemView};
use wasmtime_wasi::p2::DynOutputStream;
use wasmtime_wasi::p2::bindings::sync::filesystem::types as fst;
use wasmtime_wasi_io::async_trait;
use wasmtime_wasi_io::bytes::Bytes;
use wasmtime_wasi_io::poll::Pollable;
use wasmtime_wasi_io::streams::{OutputStream, StreamError, StreamResult};

use crate::store::PluginState;

/// What a new directory entry (file, folder, link) costs, whatever its size.
pub const ENTRY_BYTES: u64 = 4096;

/// What one `write` call on a stream may carry (as in Wasmtime's own).
const STREAM_PERMIT: usize = 64 * 1024;

/// An open file's identity: the hash Wasmtime gives of (device, inode).
type Key = (u64, u64);

/// How many descriptors' identities are remembered before dead ones are
/// dropped from the list.
const PRUNE_AT: usize = 1024;

/// One plugin's count.
pub struct Account {
    quota: u64,
    used: u64,
    /// Entries this run made and has not removed (what may be given back).
    entries: u64,
    /// Open files by identity: a file lives while any `Arc` is out.
    open: HashMap<Key, Vec<Weak<StdFile>>>,
    /// Bytes of files that were unlinked while still open: given back when
    /// the last handle is gone.
    pending: Vec<(Vec<Weak<StdFile>>, u64)>,
}

pub type Shared = Arc<Mutex<Account>>;

impl Account {
    pub fn new(quota: u64, used: u64) -> Shared {
        Arc::new(Mutex::new(Account {
            quota,
            used,
            entries: 0,
            open: HashMap::new(),
            pending: Vec::new(),
        }))
    }

    fn settle(&mut self) {
        for (weaks, bytes) in std::mem::take(&mut self.pending) {
            if weaks.iter().any(|w| w.strong_count() > 0) {
                self.pending.push((weaks, bytes));
            } else {
                self.used = self.used.saturating_sub(bytes);
            }
        }
    }

    /// Bytes that may still be added.
    fn remaining(&mut self) -> u64 {
        self.settle();
        self.quota.saturating_sub(self.used)
    }

    fn charge(&mut self, n: u64) {
        self.used = self.used.saturating_add(n);
    }

    fn credit(&mut self, n: u64) {
        self.used = self.used.saturating_sub(n);
    }

    /// Room for one more entry?
    fn may_add_entry(&mut self) -> bool {
        self.remaining() >= ENTRY_BYTES
    }

    fn added_entry(&mut self) {
        self.entries += 1;
        self.charge(ENTRY_BYTES);
    }

    fn removed_entry(&mut self) {
        if self.entries > 0 {
            self.entries -= 1;
            self.credit(ENTRY_BYTES);
        }
    }

    fn track(&mut self, key: Key, file: &Arc<StdFile>) {
        let n: usize = self.open.values().map(Vec::len).sum();
        if n >= PRUNE_AT {
            self.open.retain(|_, v| {
                v.retain(|w| w.strong_count() > 0);
                !v.is_empty()
            });
        }
        self.open.entry(key).or_default().push(Arc::downgrade(file));
    }

    /// A name for a regular file was removed (`link_count` as it was).
    fn removed_file(&mut self, key: Key, link_count: u64, size: u64) {
        self.removed_entry();
        if link_count > 1 {
            // The bytes stay under the other names.
            return;
        }
        let live: Vec<Weak<StdFile>> = self
            .open
            .remove(&key)
            .unwrap_or_default()
            .into_iter()
            .filter(|w| w.strong_count() > 0)
            .collect();
        if live.is_empty() {
            self.credit(size);
        } else {
            self.pending.push((live, size));
        }
    }
}

/// How many of `len` bytes a write at `pos` (`None`: at the end) may carry.
/// Growth is the part past the file's size now.
fn allowed(acct: &mut Account, file: &StdFile, pos: Option<u64>, len: u64) -> std::io::Result<u64> {
    let md = file.metadata()?;
    let size = md.len();
    let start = pos.unwrap_or(size);
    let Some(end) = start.checked_add(len) else {
        return Ok(0);
    };
    let room = if md.nlink() == 0 {
        // Unlinked, still open: it cannot grow (its bytes were given back
        // when the last handle goes, as of the size at the unlink).
        size
    } else {
        size.saturating_add(acct.remaining())
    };
    Ok(end.min(room).saturating_sub(start).min(len))
}

/// Write `buf` (already cut to what is allowed) and charge what the file
/// grew by. Returns the bytes written.
fn write_all_at(
    acct: &Shared,
    file: &StdFile,
    pos: Option<u64>,
    buf: &[u8],
) -> std::io::Result<usize> {
    let before = file.metadata()?.len();
    let start = pos.unwrap_or(before);
    let mut done = 0;
    let mut err = None;
    while done < buf.len() {
        match file.write_at(&buf[done..], start + done as u64) {
            Ok(0) => break,
            Ok(n) => done += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                err = Some(e);
                break;
            }
        }
    }
    let after = file.metadata().map_or(before, |m| m.len());
    lock(acct).charge(after.saturating_sub(before));
    match err {
        Some(e) if done == 0 => Err(e),
        _ => Ok(done),
    }
}

/// The plugin's error for a failed system call.
fn io_code(e: std::io::Error) -> fst::ErrorCode {
    wasmtime_wasi::p2::bindings::filesystem::types::ErrorCode::from(e).into()
}

fn no_space() -> std::io::Error {
    std::io::Error::from_raw_os_error(libc::ENOSPC)
}

// ---------------------------------------------------------------- the stream

/// The output stream of `write-via-stream` and `append-via-stream`. It
/// writes at once, on the caller's thread (as the host does for `write`),
/// so its count is always right.
struct QuotaStream {
    file: Arc<StdFile>,
    /// Where the next byte goes; `None` for append.
    pos: Option<u64>,
    acct: Shared,
}

#[async_trait]
impl Pollable for QuotaStream {
    async fn ready(&mut self) {}
}

#[async_trait]
impl OutputStream for QuotaStream {
    fn write(&mut self, bytes: Bytes) -> StreamResult<()> {
        let fail = |e: std::io::Error| StreamError::LastOperationFailed(e.into());
        if bytes.len() > STREAM_PERMIT {
            return Err(StreamError::trap("wrote more than check_write allows"));
        }
        let ok = allowed(
            &mut lock(&self.acct),
            &self.file,
            self.pos,
            bytes.len() as u64,
        )
        .map_err(fail)? as usize;
        let n = if ok == 0 {
            0
        } else {
            write_all_at(&self.acct, &self.file, self.pos, &bytes[..ok]).map_err(fail)?
        };
        if let Some(p) = &mut self.pos {
            *p += n as u64;
        }
        if n < bytes.len() {
            // What fitted is written; the rest is refused.
            return Err(fail(no_space()));
        }
        Ok(())
    }

    fn flush(&mut self) -> StreamResult<()> {
        Ok(())
    }

    fn check_write(&mut self) -> StreamResult<usize> {
        // Never 0: a stream at its limit must answer a write with an error,
        // not make the caller wait for room.
        Ok(STREAM_PERMIT)
    }
}

// ---------------------------------------------------------------- the calls

type Res<T> = wasmtime::Result<(Result<T, fst::ErrorCode>,)>;

fn dir(rep: u32) -> Resource<fst::Descriptor> {
    Resource::new_borrow(rep)
}

/// Run a real call and turn its error into the plugin's.
macro_rules! real {
    ($view:expr, $call:expr) => {
        match $call {
            Ok(v) => v,
            Err(e) => return Ok((Err(fst::Host::convert_error_code(&mut $view, e)?),)),
        }
    };
}

fn file_of(
    view: &mut wasmtime_wasi::filesystem::WasiFilesystemCtxView<'_>,
    fd: &Resource<fst::Descriptor>,
) -> wasmtime::Result<Result<(Arc<StdFile>, bool), fst::ErrorCode>> {
    Ok(match view.table.get(fd)? {
        Descriptor::File(f) => Ok((f.file.clone(), f.perms.write_not_permitted())),
        Descriptor::Dir(_) => Err(fst::ErrorCode::BadDescriptor),
    })
}

fn stat(
    view: &mut wasmtime_wasi::filesystem::WasiFilesystemCtxView<'_>,
    d: u32,
    path: &str,
) -> Option<(fst::DescriptorStat, Key)> {
    let st = fst::HostDescriptor::stat_at(view, dir(d), fst::PathFlags::empty(), path.to_string())
        .ok()?;
    let h = fst::HostDescriptor::metadata_hash_at(
        view,
        dir(d),
        fst::PathFlags::empty(),
        path.to_string(),
    )
    .ok()?;
    Some((st, (h.lower, h.upper)))
}

/// A name of this stat is gone: give back what it held.
fn gone(acct: &Shared, found: Option<(fst::DescriptorStat, Key)>) {
    let Some((st, key)) = found else { return };
    let mut a = lock(acct);
    match st.type_ {
        fst::DescriptorType::RegularFile => a.removed_file(key, st.link_count, st.size),
        fst::DescriptorType::Directory | fst::DescriptorType::SymbolicLink => a.removed_entry(),
        _ => {}
    }
}

/// Remember an opened file, so that bytes unlinked under an open handle are
/// not given back early.
pub fn opened(state: &mut PluginState, fd: &Resource<fst::Descriptor>) -> wasmtime::Result<()> {
    let acct = state.quota.clone();
    let mut view = WasiFilesystemView::filesystem(state);
    let Ok((file, _)) = file_of(&mut view, fd)? else {
        return Ok(());
    };
    let h = fst::HostDescriptor::metadata_hash(&mut view, dir(fd.rep()));
    if let Ok(h) = h {
        lock(&acct).track((h.lower, h.upper), &file);
    }
    Ok(())
}

/// The refusals and the counting around `open-at`: `before` runs before the
/// real open, `after` once it worked. `existing` is what was at the path.
pub fn open_check(
    state: &PluginState,
    creates: bool,
    existing: &Option<fst::DescriptorStat>,
) -> bool {
    !creates || existing.is_some() || lock(&state.quota).may_add_entry()
}

pub fn open_done(
    state: &mut PluginState,
    creates: bool,
    truncates: bool,
    existing: &Option<fst::DescriptorStat>,
) {
    let mut a = lock(&state.quota);
    match existing {
        None if creates => a.added_entry(),
        Some(st) if truncates && st.type_ == fst::DescriptorType::RegularFile => {
            a.credit(st.size);
        }
        _ => {}
    }
}

/// Shadow the filesystem calls that can add bytes or entries.
pub fn install(fs: &mut LinkerInstance<'_, PluginState>) -> wasmtime::Result<()> {
    fs.func_wrap(
        "[method]descriptor.write",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd, buf, offset): (Resource<fst::Descriptor>, Vec<u8>, u64)|
         -> Res<u64> {
            let acct = cx.data().quota.clone();
            let mut view = WasiFilesystemView::filesystem(cx.data_mut());
            let (file, read_only) = match file_of(&mut view, &fd)? {
                Ok(f) => f,
                Err(e) => return Ok((Err(e),)),
            };
            if read_only {
                return Ok((Err(fst::ErrorCode::NotPermitted),));
            }
            if buf.is_empty() {
                return Ok((Ok(0),));
            }
            let ok = match allowed(&mut lock(&acct), &file, Some(offset), buf.len() as u64) {
                Ok(n) => n as usize,
                Err(e) => return Ok((Err(io_code(e)),)),
            };
            if ok == 0 {
                return Ok((Err(fst::ErrorCode::InsufficientSpace),));
            }
            match write_all_at(&acct, &file, Some(offset), &buf[..ok]) {
                Ok(n) => Ok((Ok(n as u64),)),
                Err(e) => Ok((Err(io_code(e)),)),
            }
        },
    )?;
    fs.func_wrap(
        "[method]descriptor.write-via-stream",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd, offset): (Resource<fst::Descriptor>, u64)|
         -> Res<Resource<DynOutputStream>> { new_stream(&mut cx, &fd, Some(offset)) },
    )?;
    fs.func_wrap(
        "[method]descriptor.append-via-stream",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd,): (Resource<fst::Descriptor>,)|
         -> Res<Resource<DynOutputStream>> { new_stream(&mut cx, &fd, None) },
    )?;
    fs.func_wrap(
        "[method]descriptor.set-size",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd, size): (Resource<fst::Descriptor>, u64)|
         -> Res<()> {
            let acct = cx.data().quota.clone();
            let mut view = WasiFilesystemView::filesystem(cx.data_mut());
            let (file, _) = match file_of(&mut view, &fd)? {
                Ok(f) => f,
                Err(e) => return Ok((Err(e),)),
            };
            let md = match file.metadata() {
                Ok(m) => m,
                Err(e) => return Ok((Err(io_code(e)),)),
            };
            let old = md.len();
            if size > old {
                let room = if md.nlink() == 0 {
                    0
                } else {
                    lock(&acct).remaining()
                };
                if size - old > room {
                    return Ok((Err(fst::ErrorCode::InsufficientSpace),));
                }
            }
            real!(
                view,
                fst::HostDescriptor::set_size(&mut view, dir(fd.rep()), size)
            );
            let mut a = lock(&acct);
            if size > old {
                a.charge(size - old);
            } else if md.nlink() > 0 {
                // (An unlinked file's bytes come back whole, as of the
                // unlink, when it is closed.)
                a.credit(old - size);
            }
            Ok((Ok(()),))
        },
    )?;
    fs.func_wrap(
        "[method]descriptor.create-directory-at",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd, path): (Resource<fst::Descriptor>, String)|
         -> Res<()> {
            let acct = cx.data().quota.clone();
            let mut view = WasiFilesystemView::filesystem(cx.data_mut());
            if !lock(&acct).may_add_entry() {
                return Ok((Err(fst::ErrorCode::InsufficientSpace),));
            }
            real!(
                view,
                fst::HostDescriptor::create_directory_at(&mut view, dir(fd.rep()), path)
            );
            lock(&acct).added_entry();
            Ok((Ok(()),))
        },
    )?;
    fs.func_wrap(
        "[method]descriptor.symlink-at",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd, old, new): (Resource<fst::Descriptor>, String, String)|
         -> Res<()> {
            let acct = cx.data().quota.clone();
            let mut view = WasiFilesystemView::filesystem(cx.data_mut());
            if !lock(&acct).may_add_entry() {
                return Ok((Err(fst::ErrorCode::InsufficientSpace),));
            }
            real!(
                view,
                fst::HostDescriptor::symlink_at(&mut view, dir(fd.rep()), old, new)
            );
            lock(&acct).added_entry();
            Ok((Ok(()),))
        },
    )?;
    fs.func_wrap(
        "[method]descriptor.link-at",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd, flags, old, to, new): (
            Resource<fst::Descriptor>,
            fst::PathFlags,
            String,
            Resource<fst::Descriptor>,
            String,
        )|
         -> Res<()> {
            let acct = cx.data().quota.clone();
            let mut view = WasiFilesystemView::filesystem(cx.data_mut());
            if !lock(&acct).may_add_entry() {
                return Ok((Err(fst::ErrorCode::InsufficientSpace),));
            }
            real!(
                view,
                fst::HostDescriptor::link_at(
                    &mut view,
                    dir(fd.rep()),
                    flags,
                    old,
                    dir(to.rep()),
                    new
                )
            );
            lock(&acct).added_entry();
            Ok((Ok(()),))
        },
    )?;
    fs.func_wrap(
        "[method]descriptor.unlink-file-at",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd, path): (Resource<fst::Descriptor>, String)|
         -> Res<()> {
            let acct = cx.data().quota.clone();
            let mut view = WasiFilesystemView::filesystem(cx.data_mut());
            let found = stat(&mut view, fd.rep(), &path);
            real!(
                view,
                fst::HostDescriptor::unlink_file_at(&mut view, dir(fd.rep()), path)
            );
            gone(&acct, found);
            Ok((Ok(()),))
        },
    )?;
    fs.func_wrap(
        "[method]descriptor.remove-directory-at",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd, path): (Resource<fst::Descriptor>, String)|
         -> Res<()> {
            let acct = cx.data().quota.clone();
            let mut view = WasiFilesystemView::filesystem(cx.data_mut());
            let found = stat(&mut view, fd.rep(), &path);
            real!(
                view,
                fst::HostDescriptor::remove_directory_at(&mut view, dir(fd.rep()), path)
            );
            gone(&acct, found);
            Ok((Ok(()),))
        },
    )?;
    fs.func_wrap(
        "[method]descriptor.rename-at",
        |mut cx: StoreContextMut<'_, PluginState>,
         (fd, old, to, new): (
            Resource<fst::Descriptor>,
            String,
            Resource<fst::Descriptor>,
            String,
        )|
         -> Res<()> {
            let acct = cx.data().quota.clone();
            let mut view = WasiFilesystemView::filesystem(cx.data_mut());
            // What a rename over an existing name destroys (not when both
            // names are the same file: that rename does nothing).
            let source = stat(&mut view, fd.rep(), &old);
            let target = stat(&mut view, to.rep(), &new)
                .filter(|(_, k)| source.as_ref().is_none_or(|(_, s)| s != k));
            real!(
                view,
                fst::HostDescriptor::rename_at(&mut view, dir(fd.rep()), old, dir(to.rep()), new)
            );
            gone(&acct, target);
            Ok((Ok(()),))
        },
    )?;
    Ok(())
}

fn new_stream(
    cx: &mut StoreContextMut<'_, PluginState>,
    fd: &Resource<fst::Descriptor>,
    pos: Option<u64>,
) -> Res<Resource<DynOutputStream>> {
    let acct = cx.data().quota.clone();
    let mut view = WasiFilesystemView::filesystem(cx.data_mut());
    let (file, read_only) = match file_of(&mut view, fd)? {
        Ok(f) => f,
        Err(e) => return Ok((Err(e),)),
    };
    if read_only {
        return Ok((Err(fst::ErrorCode::NotPermitted),));
    }
    let stream: DynOutputStream = Box::new(QuotaStream { file, pos, acct });
    Ok((Ok(view.table.push(stream)?),))
}
