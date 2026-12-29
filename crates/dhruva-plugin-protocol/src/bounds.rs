// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Bounded decoding.
//!
//! `MAX_FRAME_BYTES` bounds the *wire* size of a frame. Decoded memory can be
//! larger than the wire (a one-byte element may become a 24-byte `Vec`), so
//! decoding is bounded in two more ways:
//!
//! 1. every collection in a message has a maximum element count (the limits
//!    below; spec §6.6 where it states one), checked as elements arrive;
//! 2. one **decode budget** per frame, charged for every collection's
//!    elements as they are allocated: `min(24 × wire bytes, 64 MiB)`, at
//!    least 1 MiB. A frame that would decode to more is refused as soon as
//!    the budget runs out (`FrameError::Decode`).
//!
//! Strings and byte strings need no charge: they are never larger in memory
//! than on the wire, so the wire cap already bounds them. Only the strings
//! with a stated limit get a cap. The factor 24 is the true worst ratio of a
//! valid message: an empty `String` (or `Vec`) is 1 wire byte and 24 bytes in
//! memory, so a table at its limits (500 rows of 64 empty cells) needs
//! exactly 24 × its wire size. A hostile frame still costs at most 64 MiB
//! plus one `Vec` growth step, so only small frames gain from the factor.
//!
//! The budget lives in a thread-local set by [`crate::read_frame`] (and the fd
//! variants) for the length of one decode and restored after, so it is not
//! process-wide state and several threads may decode at once. Decoding with
//! `postcard` directly, outside those functions, has the count caps but no
//! budget.
//!
//! These checks are about size only. What a layer, panel or draft *means*
//! (ranges, NaN, ownership, rates) is checked by the engine (plan Task 7).

use serde::de::{Error, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::cell::Cell;
use std::fmt;
use std::marker::PhantomData;

// ---- limits (spec §6.6 where it states one; otherwise a stated choice)

/// Features per layer (§6.6).
pub const MAX_FEATURES: usize = 200_000;
/// Encoded size of one whole layer, in bytes (§6.6: 32 MiB). Over it a
/// layer is refused, whether it came in one message or in parts.
pub const MAX_LAYER_BYTES: usize = 32 * 1024 * 1024;
/// Most wire bytes of one `LayerPart` body (well under `MAX_HOST_MSG_BODY`,
/// with room for the envelope).
pub const MAX_LAYER_PART_WIRE: usize = 1024 * 1024;
/// Most [`feature_cost`](crate::feature_cost) of one `LayerPart`, under the
/// engine's 4 MiB per message (wire plus decode budget).
pub const MAX_LAYER_PART_COST: usize = 3 * 1024 * 1024;
/// Points per layer feature (§6.6).
pub const MAX_FEATURE_POINTS: usize = 10_000;
/// Points in a route or track a plugin proposes or reads (choice).
pub const MAX_ROUTE_POINTS: usize = 100_000;
/// Saved routes listed, marks proposed at once (choice).
pub const MAX_LISTED: usize = 10_000;
/// Marks one read returns (nearest the box centre first). The engine clamps
/// a larger `max` in the request to this.
pub const MAX_MARKS_IN_BOX: usize = 300;
/// Tracks per page of the track list (also the largest `page_size`).
pub const MAX_TRACKS_PAGE: usize = 100;
/// Points one track read or the active-route read returns.
pub const MAX_READ_POINTS: usize = 10_000;
/// Headers in a fetch request (§10.2 plan: ≤ 20).
pub const MAX_REQUEST_HEADERS: usize = 20;
/// Headers in a fetch response (choice).
pub const MAX_RESPONSE_HEADERS: usize = 100;
/// Fetch request body (plan Task 13: 1 MiB).
pub const MAX_FETCH_BODY: usize = 1 << 20;
/// Fetched body in memory (§10.2: 4 MiB).
pub const MAX_FETCHED_BODY: usize = 4 << 20;
/// Table rows (plan Task 11: 500).
pub const MAX_TABLE_ROWS: usize = 500;
/// The most chart buttons a plugin may have.
pub const MAX_CHART_BUTTONS: usize = 3;
/// The most cells, and characters of text, of a chart button's label.
pub const MAX_BUTTON_CELLS: usize = 4;
pub const MAX_BUTTON_CHARS: usize = 40;
/// The most rows of a `Rows` node, and cells in a row's detail.
pub const MAX_UI_ROWS: usize = 200;
pub const MAX_ROW_CELLS: usize = 6;
/// The most fields `fields.show` may name.
pub const MAX_SHOWN_FIELDS: usize = 16;
/// The most fields of one `Cell::FieldHere`.
pub const MAX_FIELD_HERE_IDS: usize = 8;
/// Table columns, and cells per row (choice).
pub const MAX_TABLE_COLUMNS: usize = 64;
/// Chart series (plan Task 11: 4).
pub const MAX_SERIES: usize = 4;
/// Points per chart series (plan Task 11: 2,000).
pub const MAX_SERIES_POINTS: usize = 2000;
/// `Facts` rows (choice; same as table rows).
pub const MAX_FACTS_ROWS: usize = 500;
/// `Choice` options (choice).
pub const MAX_CHOICE_OPTIONS: usize = 256;
/// Arguments to a command or job (choice).
pub const MAX_ARGS: usize = 64;
/// Permissions in `Load` (choice; there are 6 today).
pub const MAX_PERMISSIONS: usize = 16;
/// Layers or panels a plugin offers (choice).
pub const MAX_OFFER_ITEMS: usize = 64;
/// Commands a plugin offers (choice).
pub const MAX_OFFER_COMMANDS: usize = 256;
/// Event kinds a plugin wants (choice).
pub const MAX_WANTS: usize = 16;
/// File extensions for the picker (choice).
pub const MAX_EXTENSIONS: usize = 32;
/// Settings schema and settings JSON, in bytes (§6.6: 64 KiB).
pub const MAX_SETTINGS_BYTES: usize = 64 * 1024;
/// Longest storage file name the wire decodes, in bytes. The rule (spec
/// §10.3) is 255; the decoder is looser, and the engine says no to a name
/// over the rule. A name that cannot even decode would cost the plugin its
/// host.
pub const MAX_STORAGE_NAME_WIRE: usize = 1024;
/// Plugin id, in bytes (plan: ≤ 128).
pub const MAX_PLUGIN_ID_BYTES: usize = 128;
/// Notice title, in chars (plan Task 11: 80).
pub const MAX_NOTICE_TITLE_CHARS: usize = 80;
/// Notice text, in chars (plan Task 11: 300).
pub const MAX_NOTICE_TEXT_CHARS: usize = 300;
/// Text field value, in chars (plan Task 11: 1,000).
pub const MAX_TEXT_FIELD_CHARS: usize = 1000;

/// Least decode budget, so small honest messages are never refused.
pub const MIN_DECODE_BUDGET: usize = 1024 * 1024;
/// Most decoded memory one frame may use for collections.
pub const MAX_DECODE_BUDGET: usize = 64 * 1024 * 1024;
/// Budget factor over the wire size.
pub const DECODE_BUDGET_FACTOR: usize = 24;

/// The decode budget for a frame body of `wire_bytes`.
pub fn decode_budget(wire_bytes: usize) -> usize {
    wire_bytes
        .saturating_mul(DECODE_BUDGET_FACTOR)
        .clamp(MIN_DECODE_BUDGET, MAX_DECODE_BUDGET)
}

// ---- the budget (thread-local, scoped to one decode)

thread_local! {
    static BUDGET: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Sets the budget for this thread; restores the previous one on drop.
pub(crate) struct BudgetGuard {
    previous: Option<usize>,
    start: usize,
}

impl BudgetGuard {
    pub(crate) fn new(bytes: usize) -> Self {
        BudgetGuard {
            previous: BUDGET.replace(Some(bytes)),
            start: bytes,
        }
    }

    /// Bytes taken from the budget so far.
    pub(crate) fn charged(&self) -> usize {
        self.start - BUDGET.get().unwrap_or(self.start)
    }
}

impl Drop for BudgetGuard {
    fn drop(&mut self) {
        BUDGET.set(self.previous);
    }
}

/// Take `bytes` from the budget; false if there is not enough left.
fn charge(bytes: usize) -> bool {
    BUDGET.with(|b| match b.get() {
        None => true,
        Some(left) if bytes <= left => {
            b.set(Some(left - bytes));
            true
        }
        Some(_) => false,
    })
}

// ---- bounded collections

struct Capped<T, const MAX: usize>(Vec<T>);

impl<'de, T: Deserialize<'de>, const MAX: usize> Deserialize<'de> for Capped<T, MAX> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T, const MAX: usize>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>, const MAX: usize> Visitor<'de> for V<T, MAX> {
            type Value = Capped<T, MAX>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a sequence of at most {MAX} elements")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let elem = size_of::<T>().max(1);
                let over_budget = || A::Error::custom("decode budget exceeded");
                // An honest sender's length is exact, so reserve it at once;
                // a lying one runs into the cap or the budget, not the heap.
                let hint = seq.size_hint().unwrap_or(0).min(MAX);
                let mut v: Vec<T> = Vec::new();
                if hint > 0 {
                    if !charge(hint.saturating_mul(elem)) {
                        return Err(over_budget());
                    }
                    v.reserve_exact(hint);
                }
                while let Some(x) = seq.next_element::<T>()? {
                    if v.len() >= MAX {
                        return Err(A::Error::custom(format!("more than {MAX} elements")));
                    }
                    if v.len() == v.capacity() {
                        // Grow by doubling, but charge what is added.
                        let new_cap = v.capacity().saturating_mul(2).max(4).min(MAX);
                        if !charge((new_cap - v.capacity()).saturating_mul(elem)) {
                            return Err(over_budget());
                        }
                        v.reserve_exact(new_cap - v.len());
                    }
                    v.push(x);
                }
                Ok(Capped(v))
            }
        }

        d.deserialize_seq(V::<T, MAX>(PhantomData))
    }
}

/// `deserialize_with` for a `Vec<T>` of at most `MAX` elements.
pub(crate) fn capped_vec<'de, D, T, const MAX: usize>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Capped::<T, MAX>::deserialize(d).map(|c| c.0)
}

/// `deserialize_with` for a `u16` of at most `MAX`.
pub(crate) fn capped_u16<'de, D: Deserializer<'de>, const MAX: usize>(
    d: D,
) -> Result<u16, D::Error> {
    let v = u16::deserialize(d)?;
    if usize::from(v) > MAX {
        return Err(D::Error::custom(format!("more than {MAX}")));
    }
    Ok(v)
}

/// `deserialize_with` for table rows: at most `ROWS` rows of `COLS` cells.
pub(crate) fn capped_rows<'de, D, const ROWS: usize, const COLS: usize>(
    d: D,
) -> Result<Vec<Vec<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    let rows = Capped::<Capped<String, COLS>, ROWS>::deserialize(d)?;
    Ok(rows.0.into_iter().map(|c| c.0).collect())
}

/// `deserialize_with` for data-table rows: at most `ROWS` rows of `COLS` cells.
pub(crate) fn capped_cells<'de, D, const ROWS: usize, const COLS: usize>(
    d: D,
) -> Result<Vec<Vec<crate::Cell>>, D::Error>
where
    D: Deserializer<'de>,
{
    let rows = Capped::<Capped<crate::Cell, COLS>, ROWS>::deserialize(d)?;
    Ok(rows.0.into_iter().map(|c| c.0).collect())
}

// ---- bounded byte strings and strings

/// `deserialize_with` for `Vec<u8>` of at most `MAX` bytes. Same wire form as
/// a sequence of `u8`.
pub(crate) fn capped_bytes<'de, D: Deserializer<'de>, const MAX: usize>(
    d: D,
) -> Result<Vec<u8>, D::Error> {
    struct V<const MAX: usize>;

    impl<'de, const MAX: usize> Visitor<'de> for V<MAX> {
        type Value = Vec<u8>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "at most {MAX} bytes")
        }

        fn visit_bytes<E: Error>(self, b: &[u8]) -> Result<Vec<u8>, E> {
            if b.len() > MAX {
                return Err(E::custom(format!("more than {MAX} bytes")));
            }
            Ok(b.to_vec())
        }
    }

    d.deserialize_bytes(V::<MAX>)
}

/// Limit kinds for [`capped_str`].
struct Limit<const MAX: usize, const CHARS: bool>;

impl<'de, const MAX: usize, const CHARS: bool> Visitor<'de> for Limit<MAX, CHARS> {
    type Value = String;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a string of at most {MAX} {}",
            if CHARS { "chars" } else { "bytes" }
        )
    }

    fn visit_str<E: Error>(self, s: &str) -> Result<String, E> {
        let n = if CHARS { s.chars().count() } else { s.len() };
        if n > MAX {
            return Err(E::custom(format!("string longer than {MAX}")));
        }
        Ok(s.to_owned())
    }
}
fn capped_str<'de, D: Deserializer<'de>, const MAX: usize, const CHARS: bool>(
    d: D,
) -> Result<String, D::Error> {
    d.deserialize_str(Limit::<MAX, CHARS>)
}

/// A string of at most `MAX` UTF-8 bytes.
pub(crate) fn bytes_str<'de, D: Deserializer<'de>, const MAX: usize>(
    d: D,
) -> Result<String, D::Error> {
    capped_str::<D, MAX, false>(d)
}

/// A string of at most `MAX` chars.
pub(crate) fn chars_str<'de, D: Deserializer<'de>, const MAX: usize>(
    d: D,
) -> Result<String, D::Error> {
    capped_str::<D, MAX, true>(d)
}

/// `deserialize_with` for `Option<Vec<u8>>` of at most `MAX` bytes, in the
/// wire form of `Option<Vec<u8>>` (a byte string decodes in one step).
pub(crate) fn opt_capped_bytes<'de, D: Deserializer<'de>, const MAX: usize>(
    d: D,
) -> Result<Option<Vec<u8>>, D::Error> {
    struct B<const MAX: usize>(Vec<u8>);
    impl<'de, const MAX: usize> Deserialize<'de> for B<MAX> {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            capped_bytes::<D, MAX>(d).map(B)
        }
    }
    Ok(Option::<B<MAX>>::deserialize(d)?.map(|b| b.0))
}

/// `serialize_with` for `Vec<u8>`: the same wire form as the default (length,
/// then the bytes), written in one step instead of byte by byte.
pub(crate) fn ser_bytes<S: serde::Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_bytes(b)
}

/// `serialize_with` for `Option<Vec<u8>>`, as [`ser_bytes`].
pub(crate) fn ser_opt_bytes<S: serde::Serializer>(
    b: &Option<Vec<u8>>,
    s: S,
) -> Result<S::Ok, S::Error> {
    struct B<'a>(&'a [u8]);
    impl serde::Serialize for B<'_> {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_bytes(self.0)
        }
    }
    match b {
        Some(b) => s.serialize_some(&B(b)),
        None => s.serialize_none(),
    }
}

/// An optional string of at most `MAX` chars.
pub(crate) fn opt_chars_str<'de, D: Deserializer<'de>, const MAX: usize>(
    d: D,
) -> Result<Option<String>, D::Error> {
    struct S<const MAX: usize>(String);
    impl<'de, const MAX: usize> Deserialize<'de> for S<MAX> {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            chars_str::<D, MAX>(d).map(S)
        }
    }
    Ok(Option::<S<MAX>>::deserialize(d)?.map(|s| s.0))
}

/// An optional string of at most `MAX` UTF-8 bytes.
pub(crate) fn opt_bytes_str<'de, D: Deserializer<'de>, const MAX: usize>(
    d: D,
) -> Result<Option<String>, D::Error> {
    struct S<const MAX: usize>(String);
    impl<'de, const MAX: usize> Deserialize<'de> for S<MAX> {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            bytes_str::<D, MAX>(d).map(S)
        }
    }
    Ok(Option::<S<MAX>>::deserialize(d)?.map(|s| s.0))
}
