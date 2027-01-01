// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::MsgError;

/// One message found in a file: from the `GRIB` marker to the closing `7777`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawMessage<'a> {
    /// 1 or 2.
    pub edition: u8,
    /// Position of the message in the scanned bytes.
    pub offset: usize,
    /// The whole message, `GRIB` to `7777`.
    pub bytes: &'a [u8],
    /// Position in the scan result (0-based, bad messages count too).
    pub index: usize,
}

const MAGIC: &[u8; 4] = b"GRIB";
const END: &[u8; 4] = b"7777";

fn find_magic(bytes: &[u8], from: usize) -> Option<usize> {
    let hay = bytes.get(from..)?;
    hay.windows(4).position(|w| w == MAGIC).map(|p| p + from)
}

/// Find every message in `bytes`.
///
/// A message that is cut short, has an odd edition or does not end in `7777`
/// gives an `Err`; scanning then carries on from the next `GRIB` after it.
pub fn scan(bytes: &[u8]) -> Vec<Result<RawMessage<'_>, MsgError>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(start) = find_magic(bytes, pos) {
        let index = out.len();
        match read_one(bytes, start, index) {
            Ok(m) => {
                pos = start + m.bytes.len();
                out.push(Ok(m));
            }
            Err(reason) => {
                out.push(Err(MsgError::new(index, reason)));
                pos = start + 4;
            }
        }
    }
    out
}

fn read_one(bytes: &[u8], start: usize, index: usize) -> Result<RawMessage<'_>, String> {
    let head = bytes
        .get(start..start + 8)
        .ok_or("cut short in the header")?;
    let edition = head[7];
    let len: usize = match edition {
        2 => {
            let h = bytes
                .get(start + 8..start + 16)
                .ok_or("cut short in the header")?;
            let v = u64::from_be_bytes(h.try_into().map_err(|_| "bad header")?);
            usize::try_from(v).map_err(|_| "length too large")?
        }
        1 => (usize::from(head[4]) << 16) | (usize::from(head[5]) << 8) | usize::from(head[6]),
        e => return Err(format!("unknown GRIB edition {e}")),
    };
    let min = if edition == 2 { 20 } else { 12 };
    if len < min {
        return Err(format!(
            "length {len} is too short for a GRIB{edition} message"
        ));
    }
    let end = start.checked_add(len).ok_or("length too large")?;
    let msg = bytes.get(start..end).ok_or_else(|| {
        format!(
            "cut short: needs {len} bytes, {} left in the file",
            bytes.len() - start
        )
    })?;
    if msg.get(len - 4..) != Some(&END[..]) {
        return Err("does not end with 7777 (damaged or cut short)".into());
    }
    Ok(RawMessage {
        edition,
        offset: start,
        bytes: msg,
        index,
    })
}
