// SPDX-License-Identifier: GPL-3.0-or-later
//! Streaming GPX reader that is safe on hostile files.
//!
//! The reader never builds the whole document. It hands each item to a
//! [`GpxSink`] as soon as the item ends, so memory does not grow with the
//! file. See `docs/superpowers/specs/2026-12-21-navigation-basics-design.md` §2.5.

mod ids;
mod model;
mod read;
mod write;

pub use ids::{DHRUVA_GPX_NAMESPACE, id_for};
pub use model::{
    Collect, GpxFileError, GpxPoint, GpxRoute, GpxSink, GpxTrackHead, Limits, Problem, ReadSummary,
    SinkStop, TRACK_POINT_LIMIT,
};
pub use read::{read, read_file};
pub use write::GpxWriter;
