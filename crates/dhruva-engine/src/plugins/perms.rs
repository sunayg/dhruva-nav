// SPDX-License-Identifier: GPL-3.0-or-later

//! The permission check (spec §6.7, §7.3).
//!
//! The engine asks this for **every** request a plugin makes, whatever the
//! host already checked: the host's own check is only a second line. It
//! asks the store, not a copy kept in memory, so a revoke is in force at the
//! next request with no reload. Anything doubtful refuses: a plugin that is
//! not in the store, a row that cannot be read (damaged, unknown permission
//! names), a store that cannot be opened.

use dhruva_plugin_protocol::Permission;

use super::PluginStore;

/// `p` is granted to plugin `id` and not revoked. A read error is "no".
pub fn allowed(store: &PluginStore, id: &str, p: Permission) -> bool {
    match store.get(id) {
        Ok(Some(row)) => row.granted.contains(&p) && !row.revoked.contains(&p),
        Ok(None) => false,
        Err(e) => {
            eprintln!("dhruva: plugin {id}: cannot read its permissions, refusing: {e}");
            false
        }
    }
}
