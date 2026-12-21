// SPDX-License-Identifier: GPL-3.0-or-later
//! Big-endian bit reader, as libtcd `bit_unpack` (public domain).
//! Every read is bounds-checked.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitsError {
    RunsPastEnd,
    StringTooLong,
}

impl fmt::Display for BitsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BitsError::RunsPastEnd => write!(f, "runs past the end"),
            BitsError::StringTooLong => write!(f, "string too long"),
        }
    }
}

impl std::error::Error for BitsError {}

pub struct BitReader<'a> {
    buf: &'a [u8],
    pos: u64,
}

impl<'a> BitReader<'a> {
    pub fn new(buf: &'a [u8], start_bit: u64) -> Self {
        BitReader {
            buf,
            pos: start_bit,
        }
    }

    /// Current position in bits from the start of the buffer.
    pub fn pos(&self) -> u64 {
        self.pos
    }

    fn total_bits(&self) -> u64 {
        (self.buf.len() as u64).saturating_mul(8)
    }

    /// Up to 32 bits, most significant bit first.
    pub fn unsigned(&mut self, bits: u32) -> Result<u32, BitsError> {
        if bits > 32 {
            return Err(BitsError::RunsPastEnd);
        }
        let end = self
            .pos
            .checked_add(u64::from(bits))
            .ok_or(BitsError::RunsPastEnd)?;
        if end > self.total_bits() {
            return Err(BitsError::RunsPastEnd);
        }
        let mut v: u64 = 0;
        let mut p = self.pos;
        // Take whole runs of bits from one byte at a time.
        while p < end {
            let byte = self
                .buf
                .get((p >> 3) as usize)
                .copied()
                .ok_or(BitsError::RunsPastEnd)?;
            let used = (p & 7) as u32;
            let n = (8 - used).min((end - p) as u32);
            let chunk = (u32::from(byte) >> (8 - used - n)) & ((1u32 << n) - 1);
            v = (v << n) | u64::from(chunk);
            p += u64::from(n);
        }
        self.pos = end;
        Ok(v as u32)
    }

    /// Skip `bits` bits.
    pub fn skip(&mut self, bits: u64) -> Result<(), BitsError> {
        let end = self
            .pos
            .checked_add(bits)
            .filter(|&e| e <= self.total_bits())
            .ok_or(BitsError::RunsPastEnd)?;
        self.pos = end;
        Ok(())
    }

    /// Two's-complement field of `bits` bits.
    pub fn signed(&mut self, bits: u32) -> Result<i32, BitsError> {
        let v = self.unsigned(bits)?;
        if bits == 0 {
            return Ok(0);
        }
        if bits >= 32 {
            return Ok(v as i32);
        }
        if v & (1 << (bits - 1)) != 0 {
            Ok((i64::from(v) - (1i64 << bits)) as i32)
        } else {
            Ok(v as i32)
        }
    }

    /// NUL-terminated Latin-1 string of at most `max_len` bytes (not counting the NUL).
    pub fn cstring(&mut self, max_len: usize) -> Result<String, BitsError> {
        let mut out = String::new();
        let mut n = 0usize;
        loop {
            let c = self.unsigned(8)? as u8;
            if c == 0 {
                return Ok(out);
            }
            if n >= max_len {
                return Err(BitsError::StringTooLong);
            }
            out.push(char::from(c));
            n += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_bits_read_nothing() {
        let buf = [0xff];
        let mut r = BitReader::new(&buf, 5);
        assert_eq!(r.unsigned(0).unwrap(), 0);
        assert_eq!(r.pos(), 5);
    }

    #[test]
    fn thirty_two_bits_at_offset_three() {
        // bits 3..35 of 0xA5 5A 3C C3 F0
        // 10100101 01011010 00111100 11000011 11110000
        //    00101 01011010 00111100 11000011 111      -> 32 bits
        let buf = [0xA5, 0x5A, 0x3C, 0xC3, 0xF0];
        let mut r = BitReader::new(&buf, 3);
        assert_eq!(
            r.unsigned(32).unwrap(),
            0b0010_1010_1101_0001_1110_0110_0001_1111
        );
        assert_eq!(r.pos(), 35);
    }

    #[test]
    fn unsigned_across_byte_boundary() {
        // 1010 1100 | 0101 0000
        let buf = [0b1010_1100, 0b0101_0000];
        let mut r = BitReader::new(&buf, 0);
        assert_eq!(r.unsigned(3).unwrap(), 0b101);
        assert_eq!(r.unsigned(7).unwrap(), 0b011_0001);
        assert_eq!(r.pos(), 10);
        let mut r = BitReader::new(&buf, 6);
        assert_eq!(r.unsigned(4).unwrap(), 0b0001);
    }

    #[test]
    fn unsigned_32_bits() {
        let buf = [0xff, 0xff, 0xff, 0xfe, 0x80];
        let mut r = BitReader::new(&buf, 0);
        assert_eq!(r.unsigned(32).unwrap(), 0xffff_fffe);
    }

    #[test]
    fn signed_all_ones_is_minus_one() {
        let buf = [0xff, 0xff];
        for bits in [1, 5, 9, 16] {
            let mut r = BitReader::new(&buf, 0);
            assert_eq!(r.signed(bits).unwrap(), -1, "bits {bits}");
        }
        let buf = [0b0111_1111];
        assert_eq!(BitReader::new(&buf, 0).signed(8).unwrap(), 127);
        let buf = [0b1000_0000];
        assert_eq!(BitReader::new(&buf, 0).signed(8).unwrap(), -128);
    }

    #[test]
    fn reading_past_the_end_is_error() {
        let buf = [0xab];
        let mut r = BitReader::new(&buf, 0);
        assert_eq!(r.unsigned(9), Err(BitsError::RunsPastEnd));
        assert_eq!(r.pos(), 0);
        let mut r = BitReader::new(&buf, 5);
        assert_eq!(r.unsigned(4), Err(BitsError::RunsPastEnd));
        assert!(BitReader::new(&buf, u64::MAX).unsigned(8).is_err());
        assert!(BitReader::new(&buf, 0).unsigned(33).is_err());
        assert!(BitReader::new(&[], 0).signed(1).is_err());
    }

    #[test]
    fn skip_moves_and_checks() {
        let buf = [0b1010_1100, 0b0101_0000];
        let mut r = BitReader::new(&buf, 0);
        r.skip(6).unwrap();
        assert_eq!(r.unsigned(4).unwrap(), 0b0001);
        assert_eq!(r.skip(7), Err(BitsError::RunsPastEnd));
        assert_eq!(r.pos(), 10);
        assert!(r.skip(u64::MAX).is_err());
        r.skip(6).unwrap();
    }

    #[test]
    fn cstring_reads_latin1_and_stops_at_nul() {
        let buf = [b'a', 0xe9, b'z', 0, b'q'];
        let mut r = BitReader::new(&buf, 0);
        assert_eq!(r.cstring(10).unwrap(), "a\u{e9}z");
        assert_eq!(r.pos(), 32);
    }

    #[test]
    fn cstring_without_nul_is_error() {
        let buf = *b"abc";
        assert_eq!(
            BitReader::new(&buf, 0).cstring(10),
            Err(BitsError::RunsPastEnd)
        );
        let buf = [b'a', b'b', b'c', 0];
        assert_eq!(
            BitReader::new(&buf, 0).cstring(2),
            Err(BitsError::StringTooLong)
        );
        assert_eq!(BitReader::new(&buf, 0).cstring(3).unwrap(), "abc");
    }
}
