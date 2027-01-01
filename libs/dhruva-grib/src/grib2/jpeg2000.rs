// SPDX-License-Identifier: GPL-3.0-or-later

//! JPEG 2000 decoding for GRIB2 template 5.40.
//!
//! The codestream decoder is the `hayro-jpeg2000` crate (pure Rust, no
//! `unsafe`); see the README for why it was chosen. Section 7 holds a raw
//! JPEG 2000 codestream of one component whose sample values are the packed
//! integers X. This file checks the image against what section 5 promised and
//! hands back the integers. Scaling happens in `unpack.rs`.

use hayro_jpeg2000::{DecodeSettings, DecoderContext, Image};

/// Largest sample size we read back exactly: an `f32` holds 24 bits.
const MAX_BITS: u8 = 24;

/// Decode `n` samples from a section 7 payload holding a JPEG 2000 image.
///
/// `bits` is the bit count of section 5; the codestream must agree with it.
pub(crate) fn decode_samples(data: &[u8], n: usize, bits: u32) -> Result<Vec<u32>, String> {
    let settings = DecodeSettings {
        strict: true,
        resolve_palette_indices: false,
        ..DecodeSettings::default()
    };
    let image =
        Image::new(data, &settings).map_err(|e| format!("JPEG 2000 data is damaged: {e}"))?;
    let points = u64::from(image.width()) * u64::from(image.height());
    if points != n as u64 {
        return Err(format!(
            "JPEG 2000 image is {} x {} but section 5 says {n} values",
            image.width(),
            image.height()
        ));
    }
    let depth = image.original_bit_depth();
    if u32::from(depth) != bits || depth > MAX_BITS {
        return Err(format!(
            "JPEG 2000 image has {depth} bits per value, section 5 says {bits}"
        ));
    }
    let mut ctx = DecoderContext::default();
    let decoded = image
        .decode(&mut ctx)
        .map_err(|e| format!("JPEG 2000 data is damaged: {e}"))?;
    let [component] = decoded.components() else {
        return Err("JPEG 2000 image has more than one component".into());
    };
    let samples = component.samples();
    if samples.len() != n {
        return Err(format!(
            "JPEG 2000 image gave {} values, section 5 says {n}",
            samples.len()
        ));
    }
    let top = ((1u32 << depth) - 1) as f32;
    Ok(samples
        .iter()
        .map(|&s| s.round().clamp(0.0, top) as u32)
        .collect())
}
