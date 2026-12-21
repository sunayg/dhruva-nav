// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Messages and framing between the Dhruva engine and the plugin host.
//!
//! The engine treats everything it reads from the host as untrusted, so
//! decoding is bounded: a frame is capped at [`MAX_FRAME_BYTES`] before any
//! allocation, and a panel tree ([`UiNode`]) is encoded flat so that decoding,
//! dropping and measuring ([`tree_depth`]) never recurse.
//!
//! Nothing here touches process-wide state (no signals, no globals, no
//! environment), so the host may also run on threads inside the app.

pub mod frame;
pub mod msg;

pub use frame::*;
pub use msg::*;

/// Version both sides send in `Hello`.
pub const PROTOCOL_VERSION: u16 = 1;
/// Largest frame body, checked before allocating.
pub const MAX_FRAME_BYTES: u32 = 16 * 1024 * 1024;
/// Most file handles one frame may carry.
pub const MAX_FDS_PER_FRAME: usize = 4;
/// Deepest panel tree the engine accepts (spec §6.6).
pub const MAX_PANEL_DEPTH: usize = 16;
