// SPDX-License-Identifier: GPL-3.0-or-later
//! Chart downloader: the source list, and (in later tasks) the HTTP client
//! and archive readers. This is the only crate that may talk to the network.

pub mod archive;
pub mod http;
pub mod mbtiles_check;
pub mod range_reader;
pub mod sources;
#[cfg(feature = "test-server")]
pub mod test_support;
