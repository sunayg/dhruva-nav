// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::{self, Read, Write};
use std::path::Path;

use crate::{Cm93Error, decode_in_place};

/// No cell file, plain or inflated, may be bigger than this.
pub const MAX_CELL_BYTES: u64 = 16 << 20;

/// A sink that refuses to grow past `MAX_CELL_BYTES`.
struct Capped {
    buf: Vec<u8>,
    refused_at: Option<u64>,
}

impl Write for Capped {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let want = self.buf.len() as u64 + data.len() as u64;
        if want > MAX_CELL_BYTES {
            self.refused_at = Some(want);
            return Err(io::Error::other("CM93 cell over the size cap"));
        }
        if self.buf.capacity() < self.buf.len() + data.len() {
            // Grow by doubling, but never past the cap, so the Vec itself
            // never holds more than MAX_CELL_BYTES.
            let target = (self.buf.capacity().max(64 << 10) * 2)
                .max(self.buf.len() + data.len())
                .min(MAX_CELL_BYTES as usize);
            self.buf.reserve_exact(target - self.buf.len());
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn corrupt(what: &str) -> Cm93Error {
    Cm93Error::Corrupt(format!("bad .xz data: {what}"))
}

/// An xz "multibyte" integer (up to 9 bytes, 7 bits each, low first).
fn multibyte(data: &[u8], pos: &mut usize) -> Result<u64, Cm93Error> {
    let mut v = 0u64;
    for i in 0..9 {
        let b = *data.get(*pos).ok_or_else(|| corrupt("cut short"))?;
        *pos += 1;
        v |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err(corrupt("bad number"))
}

/// Add up, without inflating, what the LZMA2 chunk headers of every block
/// say the data will inflate to. `lzma-rs` holds a whole block in memory
/// (and has no limit of its own), so a bomb must be refused before it runs.
/// Only the plain layout is accepted: one LZMA2 filter per block.
fn declared_size(xz: &[u8]) -> Result<u64, Cm93Error> {
    const MAGIC: [u8; 6] = [0xfd, b'7', b'z', b'X', b'Z', 0];
    if xz.len() < 12 || xz[..6] != MAGIC {
        return Err(corrupt("not an xz file"));
    }
    let kind = u32::from(xz[7] & 0x0f);
    let check_len = if kind == 0 {
        0
    } else {
        4usize << ((kind - 1) / 3)
    };
    let mut pos = 12usize;
    let mut total = 0u64;
    loop {
        let first = *xz.get(pos).ok_or_else(|| corrupt("cut short"))?;
        if first == 0 {
            return Ok(total); // the index: no more blocks
        }
        let head_len = (usize::from(first) + 1) * 4;
        let head = xz
            .get(pos..pos + head_len)
            .ok_or_else(|| corrupt("cut short"))?;
        let flags = head[1];
        if flags & 3 != 0 {
            return Err(corrupt("more than one filter"));
        }
        let mut h = 2usize;
        if flags & 0x40 != 0 {
            multibyte(head, &mut h)?;
        }
        if flags & 0x80 != 0 {
            multibyte(head, &mut h)?;
        }
        if multibyte(head, &mut h)? != 0x21 {
            return Err(corrupt("not LZMA2"));
        }
        // LZMA2 chunks (xz spec, and liblzma's lzma2_decoder).
        let mut p = pos + head_len;
        loop {
            let c = *xz.get(p).ok_or_else(|| corrupt("cut short"))?;
            let at = |i: usize| xz.get(p + i).map(|b| u64::from(*b));
            let (header, unpacked, packed) = match c {
                0 => break,
                1 | 2 => {
                    let n = (at(1).ok_or_else(|| corrupt("cut short"))? << 8
                        | at(2).ok_or_else(|| corrupt("cut short"))?)
                        + 1;
                    (3, n, n)
                }
                0x80..=0xff => {
                    let (b1, b2, b3, b4) = (at(1), at(2), at(3), at(4));
                    let (Some(b1), Some(b2), Some(b3), Some(b4)) = (b1, b2, b3, b4) else {
                        return Err(corrupt("cut short"));
                    };
                    let u = (u64::from(c & 0x1f) << 16 | b1 << 8 | b2) + 1;
                    (if c >= 0xc0 { 6 } else { 5 }, u, (b3 << 8 | b4) + 1)
                }
                _ => return Err(corrupt("bad chunk")),
            };
            total = total.saturating_add(unpacked);
            if total > MAX_CELL_BYTES {
                return Err(Cm93Error::TooBig(total));
            }
            p = p
                .saturating_add(header)
                .saturating_add(usize::try_from(packed).unwrap_or(usize::MAX));
        }
        p += 1; // the 0 end byte
        let block = p - pos;
        pos = p + (4 - block % 4) % 4 + check_len;
    }
}

/// Read one cell file and return its decoded bytes. A path ending `.xz` (any
/// case) is inflated in memory. Neither the file nor the inflated bytes may
/// pass `MAX_CELL_BYTES`.
pub fn read_cell_file(path: &Path) -> Result<Vec<u8>, Cm93Error> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len > MAX_CELL_BYTES {
        return Err(Cm93Error::TooBig(len));
    }
    // The length in the metadata can be wrong (special files): cap the read too.
    let mut raw = Vec::new();
    file.take(MAX_CELL_BYTES + 1).read_to_end(&mut raw)?;
    if raw.len() as u64 > MAX_CELL_BYTES {
        return Err(Cm93Error::TooBig(raw.len() as u64));
    }
    let is_xz = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xz"));
    let mut bytes = if is_xz {
        declared_size(&raw)?;
        let mut out = Capped {
            buf: Vec::new(),
            refused_at: None,
        };
        if let Err(e) = lzma_rs::xz_decompress(&mut io::Cursor::new(&raw), &mut out) {
            return Err(match out.refused_at {
                Some(n) => Cm93Error::TooBig(n),
                None => corrupt(&e.to_string()),
            });
        }
        out.buf
    } else {
        raw
    };
    decode_in_place(&mut bytes);
    Ok(bytes)
}
