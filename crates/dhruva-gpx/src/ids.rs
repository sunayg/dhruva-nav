// SPDX-License-Identifier: GPL-3.0-or-later
use uuid::{Uuid, uuid};

/// Dhruva's UUIDv5 namespace for GPX guids that are not UUIDs.
pub const DHRUVA_GPX_NAMESPACE: Uuid = uuid!("3b8c9933-3a31-4954-9271-ab6232429486");

/// The id for a GPX guid: a UUID is used as it is, any other text gives a
/// stable UUIDv5, and no guid gives a fresh random id.
pub fn id_for(guid: Option<&str>) -> Uuid {
    match guid {
        Some(g) => {
            let g = g.trim();
            Uuid::parse_str(g).unwrap_or_else(|_| Uuid::new_v5(&DHRUVA_GPX_NAMESPACE, g.as_bytes()))
        }
        None => Uuid::new_v4(),
    }
}
