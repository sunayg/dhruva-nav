// SPDX-License-Identifier: GPL-3.0-or-later

//! CCSDS (AEC, "szip") decoding for GRIB2 template 5.42.
//!
//! The entropy decoder is the `fieldglass-aec` crate (pure Rust, no `unsafe`,
//! checked against libaec); see the README for why it was chosen. This file
//! only maps the template 5.42 fields onto its parameters and collects the
//! samples. Scaling to physical values happens in `unpack.rs`.

use fieldglass_aec::{Flags, Params, Sink, decode};

/// The parameters of template 5.42, octets 12-25 of section 5 (those after
/// the reference value, the scale factors and the bit count).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CcsdsParams {
    pub bits_per_sample: u8,
    /// `ccsdsFlags`: the libaec flag bits (1 signed, 2 three-byte, 4 MSB,
    /// 8 preprocess, 16 restricted, 32 pad RSI).
    pub flags: u8,
    pub block_size: u8,
    pub rsi: u16,
}

/// Collects decoded samples, never more than `limit`.
struct Collect {
    out: Vec<u32>,
    limit: usize,
}

impl Sink for Collect {
    fn samples(&mut self, block: &[u32]) {
        let room = self.limit - self.out.len();
        self.out.extend_from_slice(&block[..block.len().min(room)]);
    }
    fn repeat(&mut self, value: u32, count: usize) {
        let room = self.limit - self.out.len();
        self.out.resize(self.out.len() + count.min(room), value);
    }
}

/// Decode `n` samples from a section 7 payload.
///
/// Each sample is the packed integer X as libaec leaves it: unsigned, or
/// (with the signed flag) a two's-complement value sign-extended to 32 bits.
pub(crate) fn decode_samples(p: &CcsdsParams, data: &[u8], n: usize) -> Result<Vec<u32>, String> {
    let flags = Flags::from_bits_truncate(p.flags);
    let params = Params::new(p.bits_per_sample, u16::from(p.block_size), p.rsi, flags)
        .map_err(|e| format!("CCSDS parameters in section 5 are not valid: {e}"))?;
    // A damaged section 5 can promise far more values than the data can hold;
    // refuse before allocating for them.
    if n > params.max_samples(data.len()) {
        return Err(format!(
            "CCSDS data of {} bytes cannot hold {n} values",
            data.len()
        ));
    }
    let mut sink = Collect {
        out: Vec::with_capacity(n),
        limit: n,
    };
    decode(data, &params, n, &mut sink).map_err(|e| format!("CCSDS data is damaged: {e}"))?;
    if sink.out.len() != n {
        return Err(format!(
            "CCSDS data gave {} values, section 5 says {n}",
            sink.out.len()
        ));
    }
    Ok(sink.out)
}
