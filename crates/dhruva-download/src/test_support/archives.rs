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

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
    }
    !c
}

/// A 7z archive with one file whose single coder has the given method id
/// and the given properties, and a plain (not compressed) header. The packed
/// bytes are not valid data for that method: only for header checks.
pub fn seven_z_coder(
    method_id: &[u8],
    props: &[u8],
    name: &str,
    packed: &[u8],
    unpacked: u8,
) -> Vec<u8> {
    assert!(method_id.len() < 16 && packed.len() < 0x80 && unpacked < 0x80);
    let mut h = vec![0x01, 0x04]; // Header, MainStreamsInfo
    h.extend([0x06, 0x00, 0x01, 0x09, packed.len() as u8, 0x00]); // PackInfo
    h.extend([0x07, 0x0B, 0x01, 0x00, 0x01]); // UnpackInfo, one folder, one coder
    let has_props = if props.is_empty() { 0 } else { 0x20 };
    h.push(method_id.len() as u8 | has_props); // simple coder
    h.extend(method_id);
    if !props.is_empty() {
        h.push(props.len() as u8);
        h.extend(props);
    }
    h.extend([0x0C, unpacked, 0x00]); // unpack size, end of UnpackInfo
    h.extend([0x08, 0x00]); // SubStreamsInfo (one stream per folder), end
    h.push(0x00); // end of StreamsInfo
    let utf16: Vec<u8> = name
        .encode_utf16()
        .chain([0])
        .flat_map(|c| c.to_le_bytes())
        .collect();
    h.extend([0x05, 0x01, 0x11, (utf16.len() + 1) as u8, 0x00]); // FilesInfo, Names
    h.extend(utf16);
    h.extend([0x00, 0x00]); // end of FilesInfo, end of Header
    let mut next = Vec::new();
    next.extend((packed.len() as u64).to_le_bytes());
    next.extend((h.len() as u64).to_le_bytes());
    next.extend(crc32(&h).to_le_bytes());
    let mut out = vec![b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, 0, 4];
    out.extend(crc32(&next).to_le_bytes());
    out.extend(next);
    out.extend(packed);
    out.extend(h);
    out
}

/// A zip archive with one stored entry whose central directory record
/// says it uses compression method `method` (12 is bzip2).
pub fn zip_method(name: &str, data: &[u8], method: u16) -> Vec<u8> {
    let mut bytes = zip(&[(name, data)]);
    let at = bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
        .expect("central directory record");
    bytes[at + 10..at + 12].copy_from_slice(&method.to_le_bytes());
    bytes
}

/// Only an end-of-central-directory record, claiming `entries` entries
/// and a directory of `dir_bytes` bytes. With `zip64`, a zip64 end record
/// and locator come first and carry the real numbers.
pub fn zip_forged_eocd(entries: u64, dir_bytes: u64, zip64: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if zip64 {
        let mut rec = vec![0x50, 0x4b, 0x06, 0x06];
        rec.extend(44u64.to_le_bytes());
        rec.extend([45, 0, 45, 0]);
        rec.extend([0u8; 8]); // disk numbers
        rec.extend(entries.to_le_bytes());
        rec.extend(entries.to_le_bytes());
        rec.extend(dir_bytes.to_le_bytes());
        rec.extend(0u64.to_le_bytes()); // directory offset
        out.extend(&rec);
        out.extend([0x50, 0x4b, 0x06, 0x07, 0, 0, 0, 0]);
        out.extend(0u64.to_le_bytes()); // zip64 end record at 0
        out.extend(1u32.to_le_bytes());
    }
    out.extend([0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0]);
    let (n, d): (u16, u32) = if zip64 {
        (0xFFFF, 0xFFFF_FFFF)
    } else {
        (entries as u16, dir_bytes as u32)
    };
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend(d.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // directory offset
    out.extend(0u16.to_le_bytes()); // comment length
    out
}
