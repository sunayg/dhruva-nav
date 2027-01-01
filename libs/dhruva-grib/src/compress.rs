// SPDX-License-Identifier: GPL-3.0-or-later

//! Opening `.gz` and `.bz2` files.
//!
//! The format is found from the first bytes, whatever the file is called.
//! Both decoders are pure Rust (`flate2` with miniz_oxide, `bzip2` with
//! libbz2-rs-sys), so the crate builds for `wasm32-wasip2` without a C
//! compiler.

use std::fmt;
use std::io::Read;

/// Most bytes `open` returns: 512 MiB.
pub const MAX_OPEN_BYTES: usize = 512 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// The unpacked data is longer than the limit.
    TooBig,
    /// Not a readable gzip stream (damaged or cut short).
    Gzip(String),
    /// Not a readable bzip2 stream (damaged or cut short).
    Bzip2(String),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::TooBig => write!(
                f,
                "the file is larger than {} MiB once unpacked",
                MAX_OPEN_BYTES >> 20
            ),
            OpenError::Gzip(e) => write!(f, "damaged .gz file: {e}"),
            OpenError::Bzip2(e) => write!(f, "damaged .bz2 file: {e}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// Unwrap gzip or bzip2 data; any other bytes come back as they are.
///
/// At most [`MAX_OPEN_BYTES`] come out; more gives [`OpenError::TooBig`].
pub fn open(bytes: &[u8]) -> Result<Vec<u8>, OpenError> {
    open_with_limit(bytes, MAX_OPEN_BYTES)
}

/// Like [`open`], with a limit of your own.
///
/// The decoder is read through a limit, so a bomb stops at `limit` bytes
/// and the whole output is never allocated.
pub fn open_with_limit(bytes: &[u8], limit: usize) -> Result<Vec<u8>, OpenError> {
    open_borrowed(bytes, limit).map(std::borrow::Cow::into_owned)
}

/// Like [`open_with_limit`], but plain bytes are borrowed, not copied: a
/// caller that holds a big file does not hold it twice.
pub fn open_borrowed(bytes: &[u8], limit: usize) -> Result<std::borrow::Cow<'_, [u8]>, OpenError> {
    use std::borrow::Cow;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        // Several members in a row (`cat a.gz b.gz`) read as one stream.
        read_limited(
            flate2::read::MultiGzDecoder::new(bytes),
            limit,
            OpenError::Gzip,
        )
        .map(Cow::Owned)
    } else if bytes.len() >= 4 && bytes.starts_with(b"BZh") && (b'1'..=b'9').contains(&bytes[3]) {
        read_limited(
            bzip2::read::MultiBzDecoder::new(bytes),
            limit,
            OpenError::Bzip2,
        )
        .map(Cow::Owned)
    } else if bytes.len() > limit {
        Err(OpenError::TooBig)
    } else {
        Ok(Cow::Borrowed(bytes))
    }
}

fn read_limited(
    reader: impl Read,
    limit: usize,
    err: fn(String) -> OpenError,
) -> Result<Vec<u8>, OpenError> {
    // One byte more than the limit tells "exactly full" from "too long".
    let mut out = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| err(e.to_string()))?;
    if out.len() > limit {
        return Err(OpenError::TooBig);
    }
    Ok(out)
}
