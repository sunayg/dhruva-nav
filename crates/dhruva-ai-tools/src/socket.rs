// SPDX-License-Identifier: GPL-3.0-or-later

//! What both of Dhruva's sockets share: a private socket file that one window
//! at a time listens on, reached without ever hanging.

use std::fs::{self, File};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rustix::fs::{FlockOperation, Mode, OFlags, flock};
use rustix::io::Errno;
use rustix::net::sockopt::{Timeout, set_socket_timeout};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};

use crate::gate::{GateError, make_private_folder, open_lock_file};

/// The longest path a Unix socket address holds.
const MAX_SOCKET_PATH: usize = 107;

/// A socket Dhruva listens on. Dropping it takes the socket away.
pub(crate) struct Listening {
    pub(crate) listener: OwnedFd,
    path: PathBuf,
    /// Device and inode of the socket made here.
    made: (u64, u64),
    /// Locked, so that only one window has this socket in this folder.
    _lock: File,
}

impl Listening {
    pub(crate) fn at(
        folder: &Path,
        socket_file: &str,
        lock_file: &str,
    ) -> Result<Listening, GateError> {
        make_private_folder(folder)?;
        let lock = open_lock_file(&folder.join(lock_file))?;
        match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(Errno::WOULDBLOCK) => return Err(GateError::AnotherWindow),
            Err(e) => return Err(e.into()),
        }
        let path = folder.join(socket_file);
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.file_type().is_socket() => {
                return Err(GateError::Io(io::Error::other(format!(
                    "{} is in the way. Delete it.",
                    path.display()
                ))));
            }
            Ok(_) => match connect(folder, socket_file) {
                // Left by a crash: nobody listens.
                Err(Errno::CONNREFUSED) => fs::remove_file(&path)?,
                Ok(_) | Err(Errno::AGAIN) => return Err(GateError::AnotherWindow),
                Err(e) => return Err(e.into()),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }

        let listener = private_socket()?;
        let (address, _folder) = address(folder, socket_file)?;
        rustix::net::bind(&listener, &address)?;
        let meta = fs::symlink_metadata(&path)?;
        let listening = Listening {
            listener,
            made: (meta.dev(), meta.ino()),
            path,
            _lock: lock,
        };
        // The umask may have taken the owner's bits. Before `listen`, so
        // nobody is in yet.
        rustix::fs::chmod(&listening.path, Mode::RUSR | Mode::WUSR)?;
        rustix::net::listen(&listening.listener, 16)?;
        Ok(listening)
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        if let Ok(meta) = fs::symlink_metadata(&self.path)
            && (meta.dev(), meta.ino()) == self.made
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn socket() -> Result<OwnedFd, Errno> {
    rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )
}

/// A socket whose file `bind` makes private from the start: the file takes
/// its mode from the socket.
fn private_socket() -> Result<OwnedFd, Errno> {
    let socket = socket()?;
    rustix::fs::fchmod(&socket, Mode::RUSR | Mode::WUSR)?;
    Ok(socket)
}

/// The address of the socket `file` in `folder`. A path too long for an address is
/// reached through the opened folder, which must be kept until it is used.
fn address(folder: &Path, file: &str) -> Result<(SocketAddrUnix, Option<OwnedFd>), Errno> {
    let path = folder.join(file);
    if path.as_os_str().len() <= MAX_SOCKET_PATH {
        return Ok((SocketAddrUnix::new(path)?, None));
    }
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let dir = rustix::fs::open(folder, flags, Mode::empty())?;
    let path = format!("/proc/self/fd/{}/{file}", dir.as_raw_fd());
    Ok((SocketAddrUnix::new(path)?, Some(dir)))
}

/// Connect without ever waiting: `AGAIN` means a full queue.
fn connect(folder: &Path, file: &str) -> Result<UnixStream, Errno> {
    let socket = socket()?;
    let (address, _folder) = address(folder, file)?;
    rustix::net::connect(&socket, &address)?;
    Ok(UnixStream::from(socket))
}

/// Connect, waiting until `until` for a place in the queue: `AGAIN` means
/// none came free. The wait is in the kernel's own queue, so callers that
/// keep trying can't keep taking the place first.
pub(crate) fn connect_by(folder: &Path, file: &str, until: Instant) -> Result<UnixStream, Errno> {
    let socket = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )?;
    let (address, _folder) = address(folder, file)?;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Errno::AGAIN);
        }
        set_socket_timeout(&socket, Timeout::Send, Some(left))?;
        match rustix::net::connect(&socket, &address) {
            Ok(()) => return Ok(UnixStream::from(socket)),
            Err(Errno::INTR) => {}
            Err(e) => return Err(e),
        }
    }
}

/// Whether the other end runs as user `uid`.
pub(crate) fn is_user(stream: &UnixStream, uid: u32) -> bool {
    rustix::net::sockopt::socket_peercred(stream).is_ok_and(|peer| peer.uid.as_raw() == uid)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const SOCKET_FILE: &str = "ai.sock";

    /// The file must be private from the moment `bind` makes it.
    #[test]
    fn the_socket_file_is_private_as_soon_as_it_is_bound() {
        let dir = tempfile::tempdir().unwrap();
        let listener = private_socket().unwrap();
        let (address, _folder) = address(dir.path(), SOCKET_FILE).unwrap();
        rustix::net::bind(&listener, &address).unwrap();
        let meta = fs::symlink_metadata(dir.path().join(SOCKET_FILE)).unwrap();
        assert_eq!(meta.permissions().mode() & 0o077, 0);
    }
}
