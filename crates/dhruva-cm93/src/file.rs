// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::{self, BufReader, Read};
use std::path::Path;

use crate::{Cm93Error, decode_in_place};

/// No cell file, plain or inflated, may be bigger than this.
pub const MAX_CELL_BYTES: u64 = 16 << 20;

/// The biggest LZMA2 dictionary (plus decoder overhead) we let the xz decoder
/// allocate, in KiB: 64 MiB of dictionary and 1 MiB for the rest. A cell
/// never needs more than the 16 MiB it may inflate to.
const XZ_MEM_LIMIT_KB: u32 = (64 << 10) + 1024;

fn corrupt(what: &str) -> Cm93Error {
    Cm93Error::Corrupt(format!("bad .xz data: {what}"))
}

/// Read at most `MAX_CELL_BYTES` from `r`; one byte more is `TooBig`. The
/// Vec never grows past the cap plus one byte.
fn read_capped<R: Read>(mut r: R, hint: u64) -> io::Result<Result<Vec<u8>, u64>> {
    let limit = MAX_CELL_BYTES + 1;
    let mut buf: Vec<u8> = Vec::with_capacity(hint.min(limit) as usize);
    let mut chunk = [0u8; 64 << 10];
    loop {
        let n = match r.read(&mut chunk) {
            Ok(0) => return Ok(Ok(buf)),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let want = buf.len() as u64 + n as u64;
        if want > MAX_CELL_BYTES {
            return Ok(Err(want));
        }
        if buf.capacity() < buf.len() + n {
            let target = (buf.capacity().max(64 << 10) * 2)
                .max(buf.len() + n)
                .min(limit as usize);
            buf.reserve_exact(target - buf.len());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// Read one cell file and return its decoded bytes. A path ending `.xz` (any
/// case) is inflated by a streaming decoder (`lzma-rust2`, Apache-2.0,
/// pure Rust). Neither the file nor the inflated bytes may pass
/// `MAX_CELL_BYTES`, and the decoder may not allocate a dictionary over
/// 64 MiB (it is refused before the allocation).
pub fn read_cell_file(path: &Path) -> Result<Vec<u8>, Cm93Error> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len > MAX_CELL_BYTES {
        return Err(Cm93Error::TooBig(len));
    }
    let is_xz = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xz"));
    let read = if is_xz {
        // The file itself is capped by `take`, whatever its metadata said.
        let input = BufReader::new(file.take(MAX_CELL_BYTES + 1));
        let xz = lzma_rust2::XzReader::new_mem_limit(input, true, XZ_MEM_LIMIT_KB);
        match read_capped(xz, 0) {
            Ok(r) => r,
            Err(e) => return Err(corrupt(&e.to_string())),
        }
    } else {
        read_capped(file, len)?
    };
    let mut bytes = read.map_err(Cm93Error::TooBig)?;
    decode_in_place(&mut bytes);
    Ok(bytes)
}
