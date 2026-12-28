// SPDX-License-Identifier: GPL-3.0-or-later

use dhruva_engine::{HostKind, InstallSource, InstalledPlugin, LayerPref, PluginStore};
use dhruva_plugin_protocol::Permission;
use rusqlite::{Connection, params};

fn sample(id: &str) -> InstalledPlugin {
    InstalledPlugin {
        id: id.to_string(),
        version: "1.2.3".to_string(),
        sha256: [7; 32],
        key: Some([9; 32]),
        source: InstallSource::File,
        on: true,
        granted: vec![Permission::Position, Permission::Notices],
        revoked: vec![Permission::Network],
        memory_bytes: 128 * 1024 * 1024,
        storage_bytes: 64 * 1024 * 1024,
        licence: "MIT".to_string(),
        host: HostKind::Gpl,
        notices_muted: true,
    }
}

#[test]
fn store_round_trips_a_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    assert!(s.list().is_empty());
    assert_eq!(s.get("a.b").unwrap(), None);
    let p = sample("a.b");
    s.upsert(&p).unwrap();
    assert_eq!(s.get("a.b").unwrap(), Some(p.clone()));
    assert_eq!(s.list(), vec![p.clone()]);
    // upsert replaces
    let mut q = p.clone();
    q.version = "2.0.0".into();
    q.on = false;
    q.key = None;
    q.host = HostKind::Other;
    q.source = InstallSource::Bundled;
    s.upsert(&q).unwrap();
    assert_eq!(s.list(), vec![q.clone()]);
    assert_eq!(s.get("a.b").unwrap(), Some(q));
}

#[test]
fn remove_keeps_trusted_key() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    s.upsert(&sample("a.b")).unwrap();
    s.set_trusted_key("a.b", [5; 32]).unwrap();
    s.set_settings("a.b", "{\"x\":1}").unwrap();
    s.add_strike("a.b", 10).unwrap();
    s.remove("a.b").unwrap();
    assert_eq!(s.get("a.b").unwrap(), None);
    assert_eq!(s.trusted_key("a.b"), Some([5; 32]));
    assert_eq!(s.trusted_key("other"), None);
    // removing something absent is fine
    s.remove("nope").unwrap();
}

#[test]
fn layer_pref_defaults_on_full_opacity() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    assert_eq!(
        s.layer_pref("a.b", "rings"),
        LayerPref {
            on: true,
            opacity: 1.0
        }
    );
    let p = LayerPref {
        on: false,
        opacity: 0.25,
    };
    s.set_layer_pref("a.b", "rings", p).unwrap();
    assert_eq!(s.layer_pref("a.b", "rings"), p);
    assert_eq!(s.layer_pref("a.b", "other").opacity, 1.0);
    // not a number or out of range: refused
    let bad = LayerPref {
        on: true,
        opacity: f32::NAN,
    };
    assert!(s.set_layer_pref("a.b", "rings", bad).is_err());
    assert_eq!(s.layer_pref("a.b", "rings"), p);
}

#[test]
fn master_and_internet_default_on() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    assert!(s.master_on());
    assert!(s.internet_on());
    s.set_master_on(false).unwrap();
    assert!(!s.master_on());
    assert!(s.internet_on());
    s.set_internet_on(false).unwrap();
    s.set_master_on(true).unwrap();
    assert!(s.master_on());
    assert!(!s.internet_on());
}

#[test]
fn survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    {
        let s = PluginStore::open(dir.path()).unwrap();
        s.upsert(&sample("a.b")).unwrap();
        s.set_trusted_key("a.b", [5; 32]).unwrap();
        s.set_settings("a.b", "{\"k\":true}").unwrap();
        s.set_layer_pref(
            "a.b",
            "l",
            LayerPref {
                on: false,
                opacity: 0.5,
            },
        )
        .unwrap();
        s.add_strike("a.b", 100).unwrap();
        s.add_strike("a.b", 200).unwrap();
        s.set_master_on(false).unwrap();
        s.set_internet_on(false).unwrap();
    }
    let s = PluginStore::open(dir.path()).unwrap();
    assert_eq!(s.list(), vec![sample("a.b")]);
    assert_eq!(s.trusted_key("a.b"), Some([5; 32]));
    assert_eq!(s.settings("a.b").as_deref(), Some("{\"k\":true}"));
    assert_eq!(s.settings("zzz"), None);
    assert_eq!(
        s.layer_pref("a.b", "l"),
        LayerPref {
            on: false,
            opacity: 0.5
        }
    );
    assert_eq!(s.strikes("a.b"), vec![100, 200]);
    assert!(!s.master_on());
    assert!(!s.internet_on());
    s.clear_strikes("a.b").unwrap();
    assert!(s.strikes("a.b").is_empty());
}

#[test]
fn bad_file_is_reported_not_panicking() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("plugins.sqlite"),
        b"this is not a sqlite file at all, just text padding padding padding padding",
    )
    .unwrap();
    assert!(PluginStore::open(dir.path()).is_err());
    // a missing folder is an error too
    assert!(PluginStore::open(&dir.path().join("missing")).is_err());
}

#[test]
fn newer_schema_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    drop(PluginStore::open(dir.path()).unwrap());
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    c.pragma_update(None, "user_version", 99).unwrap();
    drop(c);
    assert!(PluginStore::open(dir.path()).is_err());
}

/// A version 2 file (field layer choices by layer id) is moved on:
/// one choice for each plugin, quantity and level, the latest kept. The old
/// rows had no model: they stand for any model until one is chosen.
#[test]
fn v2_field_layer_prefs_become_v3_choices() {
    let dir = tempfile::tempdir().unwrap();
    drop(PluginStore::open(dir.path()).unwrap());
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    c.execute_batch(
        "DROP TABLE field_choices;
         CREATE TABLE field_layer_prefs (
             plugin TEXT NOT NULL,
             layer  TEXT NOT NULL,
             on_    INTEGER NOT NULL,
             look   TEXT NOT NULL,
             PRIMARY KEY (plugin, layer)
         );
         INSERT INTO field_layer_prefs VALUES
             ('org.a', 'org.a/gfs.1/WindMps/surface', 0, 'barbs'),
             ('org.a', 'org.a/gfs.2/WindMps/surface', 1, 'shading'),
             ('org.a', 'org.a/gfs.2/PressureMslPa/surface', 1, 'isolines'),
             ('org.a', 'org.a/gfs.2/WindMps/10m', 1, 'arrows'),
             ('org.b', 'org.b/x/WindMps/surface', 0, 'numbers'),
             ('org.b', 'junk', 1, 'barbs');
         PRAGMA user_version = 2;",
    )
    .unwrap();
    drop(c);
    let s = PluginStore::open(dir.path()).unwrap();
    assert_eq!(
        s.field_choice("org.a", "GFS", "WindMps", "surface"),
        Some((true, "shading".to_string())),
        "the latest choice"
    );
    assert_eq!(
        s.field_choice("org.a", "GFS", "PressureMslPa", "surface"),
        Some((true, "isolines".to_string()))
    );
    assert_eq!(
        s.field_choice("org.a", "GFS", "WindMps", "10m"),
        Some((true, "arrows".to_string()))
    );
    assert_eq!(
        s.field_choice("org.b", "GFS", "WindMps", "surface"),
        Some((false, "numbers".to_string()))
    );
    drop(s);
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    let version: i64 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 3);
    let rows: i64 = c
        .query_row("SELECT COUNT(*) FROM field_choices", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 4, "the bad row is dropped");
    drop(c);
    // A choice for one model is that model's; the old row stays for others.
    let s = PluginStore::open(dir.path()).unwrap();
    s.set_field_choice("org.a", "GFS", "WindMps", "surface", false, "barbs")
        .unwrap();
    assert_eq!(
        s.field_choice("org.a", "GFS", "WindMps", "surface"),
        Some((false, "barbs".to_string()))
    );
    assert_eq!(
        s.field_choice("org.a", "ECMWF", "WindMps", "surface"),
        Some((true, "shading".to_string()))
    );
    drop(s);
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    let old: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'field_layer_prefs'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(old, 0, "the old table is gone");
}

fn insert_raw(dir: &std::path::Path, id: &str, sha: &[u8], key: Option<&[u8]>, granted: &str) {
    let c = Connection::open(dir.join("plugins.sqlite")).unwrap();
    c.execute(
        "INSERT INTO plugins (id, version, sha256, key, source, on_, granted, revoked, \
         memory_bytes, storage_bytes, licence, host, notices_muted) \
         VALUES (?1, '1.0.0', ?2, ?3, 'file', 1, ?4, '', 1, 1, 'MIT', 'gpl', 0)",
        params![id, sha, key, granted],
    )
    .unwrap();
}

#[test]
fn bad_rows_are_errors_or_skipped_never_panics() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    s.upsert(&sample("good.one")).unwrap();
    insert_raw(dir.path(), "bad.sha", &[1u8; 31], None, "position");
    insert_raw(dir.path(), "bad.key", &[1u8; 32], Some(&[2u8; 33]), "");
    insert_raw(
        dir.path(),
        "bad.perm",
        &[1u8; 32],
        None,
        "position,teleport",
    );
    // the good plugin still loads; the bad ones are skipped by list()
    let ids: Vec<String> = s.list().into_iter().map(|p| p.id).collect();
    assert_eq!(ids, vec!["good.one".to_string()]);
    // asking for a bad one by id is an error
    assert!(s.get("bad.sha").is_err());
    assert!(s.get("bad.key").is_err());
    assert!(s.get("bad.perm").is_err());
    assert!(s.get("good.one").unwrap().is_some());
}

#[test]
fn bad_enum_text_and_negative_numbers_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    for (id, source, host, mem) in [
        ("bad.src", "carrier-pigeon", "gpl", 1i64),
        ("bad.host", "file", "quantum", 1),
        ("bad.mem", "file", "gpl", -5),
    ] {
        c.execute(
            "INSERT INTO plugins (id, version, sha256, key, source, on_, granted, revoked, \
             memory_bytes, storage_bytes, licence, host, notices_muted) \
             VALUES (?1, '1', ?2, NULL, ?3, 1, '', '', ?5, 1, 'MIT', ?4, 0)",
            params![id, &[0u8; 32][..], source, host, mem],
        )
        .unwrap();
    }
    for id in ["bad.src", "bad.host", "bad.mem"] {
        assert!(s.get(id).is_err(), "{id}");
    }
    assert!(s.list().is_empty());
}

#[test]
fn bad_stored_values_fall_back_safely() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    // wrong-length trusted key: no key, not a panic
    c.execute(
        "INSERT INTO trusted_keys (id, key) VALUES ('k', ?1)",
        params![&[1u8; 5][..]],
    )
    .unwrap();
    assert_eq!(s.trusted_key("k"), None);
    // NaN opacity in the file: default pref
    c.execute(
        "INSERT INTO layer_prefs (plugin, layer, on_, opacity) VALUES ('p', 'l', 0, 'nan')",
        [],
    )
    .unwrap();
    let p = s.layer_pref("p", "l");
    assert!(p.opacity.is_finite() && (0.0..=1.0).contains(&p.opacity));
}

/// (ever granted Position, ever granted Routes)
fn ever(s: &PluginStore, id: &str) -> (bool, bool) {
    let e = s.ever_granted(id).unwrap();
    (e.position, e.routes)
}

#[test]
fn once_granted_position_or_routes_stays_marked_until_removed() {
    let dir = tempfile::tempdir().unwrap();
    let s = PluginStore::open(dir.path()).unwrap();
    assert_eq!(ever(&s, "a.b"), (false, false));
    let mut p = sample("a.b");
    p.granted = vec![Permission::Notices];
    s.upsert(&p).unwrap();
    assert_eq!(ever(&s, "a.b"), (false, false));
    p.granted = vec![Permission::Position];
    s.upsert(&p).unwrap();
    assert_eq!(ever(&s, "a.b"), (true, false));
    // An update that asks for something else: the files stay, so does the mark.
    p.granted = vec![Permission::RoutesRead];
    s.upsert(&p).unwrap();
    p.granted = vec![];
    s.upsert(&p).unwrap();
    drop(s);
    let s = PluginStore::open(dir.path()).unwrap();
    assert_eq!(ever(&s, "a.b"), (true, true));
    s.remove("a.b").unwrap();
    s.upsert(&p).unwrap();
    assert_eq!(ever(&s, "a.b"), (false, false));
}

/// The statements of the version before the marks (`origin/main`), which
/// knows nothing of the side table.
fn old_install(c: &Connection, id: &str, granted: &str, revoked: &str) {
    let version: i64 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert!(
        version <= 3,
        "the version before refuses schema {version}: plugins off"
    );
    c.execute(
        "INSERT OR REPLACE INTO plugins (id, version, sha256, key, source, on_, granted, \
         revoked, memory_bytes, storage_bytes, licence, host, notices_muted) \
         VALUES (?1, '1.0.0', ?2, NULL, 'file', 1, ?3, ?4, 1, 1, 'MIT', 'gpl', 0)",
        params![id, &[7u8; 32][..], granted, revoked],
    )
    .unwrap();
}

fn old_remove(c: &Connection, id: &str) {
    for sql in [
        "DELETE FROM plugins WHERE id = ?1",
        "DELETE FROM plugin_settings WHERE id = ?1",
        "DELETE FROM layer_prefs WHERE plugin = ?1",
        "DELETE FROM field_choices WHERE plugin = ?1",
        "DELETE FROM strikes WHERE id = ?1",
    ] {
        c.execute(sql, [id]).unwrap();
    }
}

#[test]
fn going_back_a_version_and_forward_again_keeps_the_plugins_and_their_marks() {
    let dir = tempfile::tempdir().unwrap();
    {
        let s = PluginStore::open(dir.path()).unwrap();
        let mut p = sample("a.b");
        p.granted = vec![Permission::Position];
        p.revoked = vec![];
        s.upsert(&p).unwrap();
    }
    // Back: it opens the file, installs two plugins, updates one and removes it.
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    // Revoked, but it was granted: it may remember.
    old_install(&c, "c.d", "position,notices", "position");
    old_install(&c, "e.f", "routes_read", "");
    old_install(&c, "a.b", "notices", "");
    drop(c);
    // A Dhruva of this version that only reads sees what is granted.
    let s = PluginStore::open_read_only(dir.path()).unwrap();
    assert_eq!(ever(&s, "c.d"), (true, false));
    drop(s);
    // Forward again.
    let s = PluginStore::open(dir.path()).unwrap();
    assert_eq!(s.list().len(), 3);
    assert_eq!(ever(&s, "a.b"), (true, false), "the mark from before");
    assert_eq!(ever(&s, "c.d"), (true, false));
    assert_eq!(ever(&s, "e.f"), (false, true));
    drop(s);
    // Removed by the version before: the mark left over holds to the safe side.
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    old_remove(&c, "a.b");
    drop(c);
    let s = PluginStore::open(dir.path()).unwrap();
    assert_eq!(ever(&s, "a.b"), (false, false), "no plugin, no mark");
    let mut p = sample("a.b");
    p.granted = vec![];
    s.upsert(&p).unwrap();
    assert_eq!(ever(&s, "a.b"), (true, false));
}

/// A locked database is an error, not read as if it were whole.
#[test]
fn a_locked_database_is_not_read_around_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    drop(PluginStore::open(dir.path()).unwrap());
    let c = Connection::open(dir.path().join("plugins.sqlite")).unwrap();
    let mode: String = c
        .query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
    c.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert!(PluginStore::open_read_only(dir.path()).is_err());
    c.execute_batch("COMMIT").unwrap();
    assert!(PluginStore::open_read_only(dir.path()).is_ok());
}
