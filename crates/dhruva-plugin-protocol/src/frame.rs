// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Length-prefixed `postcard` frames.
//!
//! A frame is a `u32` little-endian length, then that many bytes of
//! `postcard`. The length is checked against [`MAX_FRAME_BYTES`] before any
//! allocation. No file handle ever travels in a frame: the plugin host holds
//! none but its socket (spec §10.3). A reader that sees handles attached
//! closes them and fails the frame ([`FrameError::UnexpectedFds`]).

use crate::bounds::{BudgetGuard, decode_budget};
use crate::msg::UiNode;
use crate::{MAX_FRAME_BYTES, MAX_PANEL_DEPTH};
use rustix::io::Errno;
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, recvmsg};
use serde::{Serialize, de::DeserializeOwned};
use std::fmt;
use std::io::{self, IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::os::unix::net::UnixStream;

#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    /// The length prefix (or the message to send) is over the cap.
    TooLarge(u32),
    /// The stream ended inside a frame.
    Truncated,
    Decode(String),
    /// Handles arrived. None are allowed: they were closed.
    UnexpectedFds,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::Io(e) => write!(f, "i/o error: {e}"),
            FrameError::TooLarge(n) => write!(f, "frame of {n} bytes is over the cap"),
            FrameError::Truncated => write!(f, "stream ended inside a frame"),
            FrameError::Decode(t) => write!(f, "cannot decode frame: {t}"),
            FrameError::UnexpectedFds => write!(f, "unexpected file handles"),
        }
    }
}

impl std::error::Error for FrameError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            FrameError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        FrameError::Io(e)
    }
}

impl From<Errno> for FrameError {
    fn from(e: Errno) -> Self {
        FrameError::Io(e.into())
    }
}

/// Encode `m` with its length prefix.
fn encode<M: Serialize>(m: &M) -> Result<Vec<u8>, FrameError> {
    let mut buf =
        postcard::to_extend(m, vec![0u8; 4]).map_err(|e| FrameError::Decode(e.to_string()))?;
    let n = u32::try_from(buf.len() - 4).unwrap_or(u32::MAX);
    check_len(n)?;
    buf[..4].copy_from_slice(&n.to_le_bytes());
    Ok(buf)
}

fn decode<M: DeserializeOwned>(body: &[u8]) -> Result<M, FrameError> {
    decode_measured(body, usize::MAX).map(|(m, _)| m)
}

/// Decode, and say how much memory the message can use: the body (strings
/// are held as they came) plus every byte the decoder charged for a
/// collection ([`crate::bounds`]). Decoding stops, with an error, as soon as
/// that sum would go over `max_cost`.
fn decode_measured<M: DeserializeOwned>(
    body: &[u8],
    max_cost: usize,
) -> Result<(M, usize), FrameError> {
    // The body, the strings the decoder copies out of it (at most the body
    // again) and the charged collections must fit together.
    let ceiling = max_cost.saturating_sub(body.len().saturating_mul(2));
    let budget = BudgetGuard::new(decode_budget(body.len()).min(ceiling));
    let (m, rest) =
        postcard::take_from_bytes::<M>(body).map_err(|e| FrameError::Decode(e.to_string()))?;
    if !rest.is_empty() {
        return Err(FrameError::Decode(format!("{} trailing bytes", rest.len())));
    }
    Ok((m, body.len().saturating_add(budget.charged())))
}

/// Read the `len` body bytes into a buffer of exactly that size (so its
/// capacity cannot double). The buffer is zeroed memory the system gives out
/// lazily, so a hostile length with no data behind it costs address space,
/// not memory; `len` is at most [`MAX_FRAME_BYTES`], and the measured readers
/// refuse a longer one for their own cap first.
fn read_body<R: Read>(r: &mut R, len: u32) -> Result<Vec<u8>, FrameError> {
    let mut body = vec![0u8; len as usize];
    match r.read_exact(&mut body) {
        Ok(()) => Ok(body),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Err(FrameError::Truncated),
        Err(e) => Err(e.into()),
    }
}

fn check_len(len: u32) -> Result<(), FrameError> {
    if len > MAX_FRAME_BYTES {
        Err(FrameError::TooLarge(len))
    } else {
        Ok(())
    }
}

pub fn write_frame<W: Write, M: Serialize>(w: &mut W, m: &M) -> Result<(), FrameError> {
    let buf = encode(m)?;
    w.write_all(&buf)?;
    w.flush()?;
    Ok(())
}

/// Read one frame. A stream that ends before the first byte gives
/// `Io(UnexpectedEof)` (the peer closed); one that ends later gives
/// `Truncated`.
///
/// Decoding is bounded in memory as well as wire size: see [`crate::bounds`]
/// (`MAX_FRAME_BYTES` bounds the wire, a per-frame decode budget and
/// per-collection caps bound memory; the engine still checks meaning). Any
/// `FrameError` is fatal for the connection: the stream may be out of step,
/// so close it.
pub fn read_frame<R: Read, M: DeserializeOwned>(r: &mut R) -> Result<M, FrameError> {
    let mut head = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match r.read(&mut head[got..]) {
            Ok(0) if got == 0 => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
            Ok(0) => return Err(FrameError::Truncated),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    let len = u32::from_le_bytes(head);
    check_len(len)?;
    decode(&read_body(r, len)?)
}

/// How many handles the receive buffer has room for. A frame is not allowed
/// to carry any; the room is only there to see (and close) what arrives.
const RECV_FDS: usize = 4;

/// Read one frame from a channel where file handles are not allowed. The
/// host holds no file handle but its socket, so a frame with handles
/// attached is a broken frame: any that arrive are closed (dropped) and the
/// read fails with `UnexpectedFds`.
///
/// Needs a blocking socket (a non-blocking one gives `Io(WouldBlock)` midway
/// and loses the frame). Bounds as for [`read_frame`]; any `FrameError`
/// (including `UnexpectedFds`) is fatal for the connection.
pub fn read_frame_no_fds<M: DeserializeOwned>(s: &UnixStream) -> Result<M, FrameError> {
    read_frame_no_fds_measured(s, usize::MAX).map(|(m, _)| m)
}

/// [`read_frame_no_fds`], and also says how much memory the decoded message
/// can use: the frame body plus the bytes the decoder charged for
/// collections. An upper bound, not an estimate: use it to cap what is queued.
///
/// `max_cost` caps what the decode may use at its peak: the body, the strings
/// copied out of it (at most the body again) and the charged collections. A
/// frame whose body is over half the cap gives `TooLarge` before the body is
/// read; one whose collections would cost more than `max_cost - 2 x body`
/// gives `Decode` as soon as the decoder's charge passes that, so memory is
/// bounded during the decode too. Both are fatal for the connection.
pub fn read_frame_no_fds_measured<M: DeserializeOwned>(
    s: &UnixStream,
    max_cost: usize,
) -> Result<(M, usize), FrameError> {
    let mut head = [0u8; 4];
    let mut got = 0;
    // Read exactly the prefix with recvmsg, so handles attached to its first
    // byte are seen; the body then needs no ancillary data.
    while got < 4 {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(RECV_FDS))];
        let mut anc = RecvAncillaryBuffer::new(&mut space);
        let r = match recvmsg(
            s,
            &mut [IoSliceMut::new(&mut head[got..])],
            &mut anc,
            RecvFlags::CMSG_CLOEXEC,
        ) {
            Ok(r) => r,
            Err(Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        };
        // Whatever arrived is an `OwnedFd`: dropping the list closes it.
        let mut arrived = false;
        for m in anc.drain() {
            if let RecvAncillaryMessage::ScmRights(it) = m {
                arrived |= it.count() > 0;
            }
        }
        if arrived || r.flags.contains(ReturnFlags::CTRUNC) {
            // (The kernel closed the handles that did not fit.)
            return Err(FrameError::UnexpectedFds);
        }
        if r.bytes == 0 {
            return Err(if got == 0 {
                io::Error::from(io::ErrorKind::UnexpectedEof).into()
            } else {
                FrameError::Truncated
            });
        }
        got += r.bytes;
    }
    let len = u32::from_le_bytes(head);
    check_len(len)?;
    if (len as usize).saturating_mul(2) > max_cost {
        return Err(FrameError::TooLarge(len));
    }
    let mut r = s;
    let body = read_body(&mut r, len)?;
    decode_measured(&body, max_cost)
}

/// Depth of a panel tree (a lone node is 1), counted without recursion and
/// stopped past [`MAX_PANEL_DEPTH`]: the result is at most 17, and 17 means
/// "too deep".
pub fn tree_depth(n: &UiNode) -> usize {
    const STOP: usize = MAX_PANEL_DEPTH + 1;
    let mut deepest = 0;
    let mut todo = vec![(n, 1usize)];
    while let Some((node, depth)) = todo.pop() {
        deepest = deepest.max(depth);
        if deepest >= STOP {
            return STOP;
        }
        todo.extend(node.children.iter().map(|c| (c, depth + 1)));
    }
    deepest
}
