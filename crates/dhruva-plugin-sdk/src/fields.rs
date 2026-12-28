// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Helpers for the `fields` interface (gridded data such as wind and waves).
//!
//! The interface itself is `dhruva_plugin_sdk::fields` in the prelude's
//! sense: `publish`, `replace`, `list-fields`, `sample`, `read-grid`,
//! `remove` and `remove-dataset` are generated from the WIT and are called
//! as `dhruva_plugin_sdk::dhruva::plugin::fields::publish(..)`; the prelude
//! re-exports the module as `fields`. This module holds what is only
//! convenience: the shapes of a grid made from a function, and the sizes a
//! field has.
//!
//! A plugin passes a whole field in one call, whatever its size (a field can
//! be about 16 MB): the host cuts it into parts for the engine and puts the
//! answer of `read-grid` together again.

use crate::dhruva::plugin::fields::{Bbox, FieldQuantity, Grid};

/// Wind and current have two values for each point (u towards east, v
/// towards north); every other quantity has one.
pub fn is_vector(q: FieldQuantity) -> bool {
    matches!(q, FieldQuantity::WindMps | FieldQuantity::CurrentMps)
}

/// Values a point has: 2 for a vector quantity, else 1.
pub fn values_per_point(q: FieldQuantity) -> usize {
    if is_vector(q) { 2 } else { 1 }
}

/// A grid of `columns` by `rows` points over `area`, with
/// `value(component, row, column)` for each value. Row 0 is the north edge,
/// column 0 the west edge. A vector quantity gets all its u values, then
/// all its v values, as the interface says.
pub fn grid_from_fn(
    area: Bbox,
    columns: u32,
    rows: u32,
    quantity: FieldQuantity,
    value: impl Fn(usize, u32, u32) -> f32,
) -> Grid {
    let comps = values_per_point(quantity);
    let mut values = Vec::with_capacity(comps * columns as usize * rows as usize);
    for c in 0..comps {
        for r in 0..rows {
            for k in 0..columns {
                values.push(value(c, r, k));
            }
        }
    }
    Grid {
        area,
        columns,
        rows,
        values,
    }
}

/// The values a grid of this shape and quantity must have.
pub fn expected_values(columns: u32, rows: u32, quantity: FieldQuantity) -> usize {
    values_per_point(quantity) * columns as usize * rows as usize
}
