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

pub mod assistant;
pub mod bounds;
pub mod chart_query;
pub mod data_check;
pub mod fields;
pub mod frame;
pub mod msg;

pub use assistant::*;
pub use bounds::*;
pub use chart_query::*;
pub use data_check::*;
pub use fields::*;
pub use frame::*;
pub use msg::*;

/// Version both sides send in `Hello`. Bumped when the wire shape changes:
/// 2 after the plugin tasks 25 (time-based layers) and 26 (route drafts with
/// named points) changed messages. 3 after the final review: `UiAction::SetFile`
/// dropped, `Symbol::S52` takes a name, and the speed quantities are
/// `-mps` (names only). 4 after plugin storage moved into the engine: no file
/// handle crosses the socket any more (`Load.data_dir`, `Reply::File` and the
/// handles in frames are gone), `Request::Storage`, `PickedRead` and
/// `PickedClose` and `Reply::Bytes`, `Size`, `Stored` and `Picked` are new,
/// and `Limits` no longer carries a used-bytes count. 5 after the field store:
/// `Request::FieldPart` and `FieldCommit` (a field in parts), `FieldsList`,
/// `FieldsRead` (the answer in parts), `FieldsSample`, `FieldRemove` and
/// `FieldRemoveDataset`, with `Reply::FieldId`, `Fields`, `GridPart` and
/// `Samples`; `ReservedService::Fields` is gone. 6 after `chart-query` moved
/// into the world: `Request::ChartCheck`, `ChartMask` and `ChartSafetyDepth`
/// with `Reply::ChartResults`, `ChartGrid` and `ChartDepth`; `Request::Reserved`
/// and `ReservedService` are gone (nothing is reserved on the wire). 7 after
/// `jobs.start`: `Request::StartJob` and `Reply::JobStarted`. 8 after the panel
/// gaps before 1.0: `UiNode` has `off` and `hints`, `UiKind::Position` has a
/// `name`, `UiAction::SetPosition` carries a [`PickedPlace`], and
/// `TimeEvent::FieldsChanged` is new. 9 after the tools for AI apps:
/// `FromHost::Loaded` has `tools`, and `Call::AssistAsk` and `Call::Assist`
/// are new.
pub const PROTOCOL_VERSION: u16 = 9;
/// Worker threads a plugin host runs plugin code on, on this device. The
/// engine counts on the same number to keep a worker free for people.
pub fn default_workers() -> usize {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    cores.saturating_sub(1).max(2)
}

/// How many of `workers` may run jobs at once: one is always kept for quick
/// calls.
pub fn job_slots(workers: usize) -> usize {
    workers.saturating_sub(1).max(1)
}

/// Largest frame body, checked before allocating.
pub const MAX_FRAME_BYTES: u32 = 16 * 1024 * 1024;
/// Largest body of any one message a host sends to the engine (a `Loaded`
/// with compiled code, a request, a result). The engine reads host frames
/// with a decode budget of 4 MiB and refuses a frame over half of it, so
/// this stays under 2 MiB with room for the envelope. One number for the
/// host's `fit_loaded` and request caps and the engine's compile cache.
pub const MAX_HOST_MSG_BODY: usize = 2 * 1024 * 1024 - 64 * 1024;
/// Longest id (layer, panel, node, command, plugin), in bytes. The engine
/// refuses longer ones, so the host refuses them first.
pub const MAX_ID_BYTES: usize = 128;
/// Longest label, name or title, in chars.
pub const MAX_LABEL_CHARS: usize = 200;
/// Longest reason why a panel node is off, in chars.
pub const MAX_OFF_CHARS: usize = 80;
/// Most display hints on one panel node.
pub const MAX_HINTS: usize = 8;
/// Longest name of a display hint, in bytes.
pub const MAX_HINT_NAME_BYTES: usize = 32;
/// Longest value of a display hint, in bytes.
pub const MAX_HINT_VALUE_BYTES: usize = 64;
/// Longest note on one point of a route draft, in chars. The engine cuts a
/// longer one. A stop's note ("Horta, stop 12 h, leave Wed 07:00") is under
/// 50; 120 keeps two short lines on the review sheet, and a long trip's
/// sheet readable, where the draft's own note may be 300.
pub const MAX_POINT_NOTE_CHARS: usize = 120;
/// Most bytes of file data in one part: a storage read or write, or a read
/// of a picked file (spec §10.3). A full part decodes under both sides'
/// message budgets.
pub const MAX_FILE_PART_BYTES: usize = 1 << 20;
/// Most memory one message from a host may use at its peak while decoding:
/// the body, the strings copied out of it (at most the body again) and every
/// byte the decoder charged for its collections
/// ([`read_frame_no_fds_measured`]). The engine reads host frames with this
/// cap; a full file part (a storage write) decodes well under it.
pub const MAX_HOST_MSG_COST: usize = 4 << 20;
/// Most nodes a decoded panel tree may have (spec §6.6).
pub const MAX_PANEL_NODES: usize = 2000;
/// Deepest panel tree the engine accepts (spec §6.6).
pub const MAX_PANEL_DEPTH: usize = 16;
