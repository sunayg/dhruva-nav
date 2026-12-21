// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Messages and framing between the Dhruva engine and the plugin host.
//!
//! The engine treats everything it reads from the host as untrusted, so
//! decoding is bounded. [`MAX_FRAME_BYTES`] bounds the *wire* size, checked
//! before any allocation. The decode *budget* and per-collection caps
//! ([`bounds`]) bound the *memory* a frame can decode to. A panel tree
//! ([`UiNode`]) is encoded flat and stops at [`MAX_PANEL_NODES`] nodes and
//! [`MAX_PANEL_DEPTH`] levels, so decoding, dropping and measuring
//! ([`tree_depth`]) never recurse. The engine (plan Task 7) still does the
//! meaning-level checks (ranges, NaN, ownership, rates).
//!
//! Nothing here touches process-wide state (no signals, no globals, no
//! environment), so the host may also run on threads inside the app.

pub mod bounds;
pub mod frame;
pub mod msg;

pub use bounds::{decode_budget, *};
pub use frame::*;
pub use msg::*;

/// Version both sides send in `Hello`.
pub const PROTOCOL_VERSION: u16 = 1;
/// Largest frame body, checked before allocating.
pub const MAX_FRAME_BYTES: u32 = 16 * 1024 * 1024;
/// Most file handles one frame may carry.
pub const MAX_FDS_PER_FRAME: usize = 4;
/// Most nodes a decoded panel tree may have (spec §6.6).
pub const MAX_PANEL_NODES: usize = 2000;
/// Deepest panel tree the engine accepts (spec §6.6).
pub const MAX_PANEL_DEPTH: usize = 16;
