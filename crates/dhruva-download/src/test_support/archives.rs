// SPDX-License-Identifier: GPL-3.0-or-later
//! Builders for small 7z and zip archives, for tests (here and in other
//! crates). The writers are only compiled with the `test-server` feature.

use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// 7z "unix extension" attribute bit: the high 16 bits are a unix mode.
const UNIX_EXT: u32 = 0x8000;

fn seven_z_with(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut w = ArchiveWriter::new(Cursor::new(Vec::new())).expect("7z writer");
    for (name, data, attrs) in entries {
        let mut e = if name.ends_with('/') {
            ArchiveEntry::new_directory(name.trim_end_matches('/'))
        } else {
            ArchiveEntry::new_file(name)
        };
        if *attrs != 0 {
            e.has_windows_attributes = true;
            e.windows_attributes = *attrs;
        }
        if e.is_directory {
            w.push_archive_entry::<&[u8]>(e, None).expect("7z dir");
        } else {
            w.push_archive_entry(e, Some(*data)).expect("7z entry");
        }
    }
    w.finish().expect("7z finish").into_inner()
}

/// A 7z archive. A name ending in `/` is a directory.
pub fn seven_z(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let e: Vec<_> = entries.iter().map(|(n, d)| (*n, *d, 0)).collect();
    seven_z_with(&e)
}

/// A 7z archive with one symbolic link.
pub fn seven_z_symlink(name: &str, target: &str) -> Vec<u8> {
    seven_z_with(&[(name, target.as_bytes(), UNIX_EXT | (0o120777 << 16))])
}

/// A 7z archive with one entry that has the given unix mode (file type
/// bits included).
pub fn seven_z_mode(name: &str, data: &[u8], mode: u32) -> Vec<u8> {
    seven_z_with(&[(name, data, UNIX_EXT | (mode << 16))])
}

/// A bomb: one file of `n_bytes` zeros in a tiny 7z.
pub fn zeros_7z(n_bytes: u64) -> Vec<u8> {
    let mut w = ArchiveWriter::new(Cursor::new(Vec::new())).expect("7z writer");
    let zeros = std::io::repeat(0).take(n_bytes);
    w.push_archive_entry(ArchiveEntry::new_file("zeros.bin"), Some(zeros))
        .expect("7z zeros");
    w.finish().expect("7z finish").into_inner()
}

fn stored() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
}

/// A zip archive (stored, not compressed). A name ending in `/` is a
/// directory.
pub fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        if name.ends_with('/') {
            w.add_directory(*name, stored()).expect("zip dir");
        } else {
            w.start_file(*name, stored()).expect("zip entry");
            w.write_all(data).expect("zip data");
        }
    }
    w.finish().expect("zip finish").into_inner()
}

/// A zip archive with one symbolic link.
pub fn zip_symlink(name: &str, target: &str) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.add_symlink(name, target, stored()).expect("zip symlink");
    w.finish().expect("zip finish").into_inner()
}

/// A zip archive with one entry that has the given unix mode (file type
/// bits included). The writer keeps only permission bits, so the central
/// directory record is patched.
pub fn zip_mode(name: &str, data: &[u8], mode: u32) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file(name, stored()).expect("zip entry");
    w.write_all(data).expect("zip data");
    let mut bytes = w.finish().expect("zip finish").into_inner();
    let at = bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
        .expect("central directory record");
    // Made-by host 3 (unix); the unix mode sits in the high 16 bits of the
    // external attributes, at offset 38.
    bytes[at + 5] = 3;
    bytes[at + 38..at + 42].copy_from_slice(&(mode << 16).to_le_bytes());
    bytes
}

/// Deterministic pseudo-random bytes (xorshift64*): they do not compress.
pub fn random_bytes(seed: u64, n: usize) -> Vec<u8> {
    let mut s = seed | 1;
    let mut out = Vec::with_capacity(n + 8);
    while out.len() < n {
        s ^= s >> 12;
        s ^= s << 25;
        s ^= s >> 27;
        out.extend_from_slice(&s.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes());
    }
    out.truncate(n);
    out
}
