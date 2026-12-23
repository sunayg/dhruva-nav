// SPDX-License-Identifier: GPL-3.0-or-later
//! `Read + Seek` over a remote file, fetched in blocks with HTTP ranges.
//! The archive readers use it to look at a header without downloading the
//! file.

use crate::http::Client;
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};

/// Bytes per fetched block.
pub const BLOCK_BYTES: u64 = 256 * 1024;
/// Most blocks kept in memory.
pub const MAX_BLOCKS: usize = 32;

pub struct RangeReader<'a> {
    client: &'a Client,
    url: String,
    length: u64,
    pos: u64,
    /// Least recently used first.
    blocks: VecDeque<(u64, Vec<u8>)>,
}

impl<'a> RangeReader<'a> {
    pub fn new(c: &'a Client, url: &str, length: u64) -> Self {
        RangeReader {
            client: c,
            url: url.to_string(),
            length,
            pos: 0,
            blocks: VecDeque::new(),
        }
    }

    /// Index in `self.blocks` of block number `n`, fetched if needed.
    fn block(&mut self, n: u64) -> io::Result<usize> {
        if let Some(i) = self.blocks.iter().position(|(k, _)| *k == n) {
            let b = self.blocks.remove(i).expect("index just found");
            self.blocks.push_back(b);
            return Ok(self.blocks.len() - 1);
        }
        let start = n * BLOCK_BYTES;
        let len = BLOCK_BYTES.min(self.length - start);
        let bytes = self
            .client
            .fetch_range(&self.url, start, len)
            .map_err(io::Error::other)?;
        if self.blocks.len() >= MAX_BLOCKS {
            self.blocks.pop_front();
        }
        self.blocks.push_back((n, bytes));
        Ok(self.blocks.len() - 1)
    }
}

impl Read for RangeReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.length {
            return Ok(0);
        }
        let n = self.pos / BLOCK_BYTES;
        let i = self.block(n)?;
        let data = &self.blocks[i].1;
        let off = (self.pos - n * BLOCK_BYTES) as usize;
        if off >= data.len() {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        let k = buf.len().min(data.len() - off);
        buf[..k].copy_from_slice(&data[off..off + k]);
        self.pos += k as u64;
        Ok(k)
    }
}

impl Seek for RangeReader<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let new = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => self.length.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        match new {
            Some(p) => {
                self.pos = p;
                Ok(p)
            }
            None => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of the file",
            )),
        }
    }
}
