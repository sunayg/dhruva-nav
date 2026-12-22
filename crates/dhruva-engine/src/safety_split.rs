// SPDX-License-Identifier: GPL-3.0-or-later

//! The split from one file to two: moves the safety keys from the main file
//! into the safety store, and keeps the two files paired (spec §5, §6).

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use crate::error::EngineError;
use crate::safety_store::{KEY_MOB, KEY_MOB_UNREADABLE, META_LOST, SafetyStore};
use crate::store::Store;

type Result<T> = std::result::Result<T, EngineError>;

/// A point in `split` after which a test makes it stop, as a crash would.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitStep {
    /// The safety transaction has committed (`migrated` is set).
    KeysCopied,
    /// Main has been tidied (version 5, safety keys deleted).
    MainTidied,
}

/// What `split` found.
pub(crate) struct SplitOutcome {
    /// Main was already paired with another safety store, so whatever the
    /// old one held is gone (or an earlier open found that and nobody has
    /// cleared the `lost` marker yet). The caller fails safe.
    pub safety_lost: bool,
    /// Main's `mob` was not copied because the safety file already held a
    /// different one (a MOB pressed before the split). Its text has been
    /// copied to a free `mob_unreadable*` key; the engine merges its marks
    /// into the live MOB.
    pub dropped_mob: Option<String>,
}

/// Bring the two files into step. See the table in the plan (Task 2) and
/// spec §5 and §6. `stop_after` ends the call with an error right after that
/// step, to test a crash there.
pub(crate) fn split(
    safety: &mut SafetyStore,
    main: Option<&mut Store>,
    now: DateTime<Utc>,
    stop_after: Option<SplitStep>,
) -> Result<SplitOutcome> {
    let stop = |step| {
        if stop_after == Some(step) {
            Err(EngineError::Store("stopped for a test".into()))
        } else {
            Ok(())
        }
    };
    // A read error stops here: guessing "new" could copy old keys over live
    // safety state.
    if safety.is_new()? {
        let Some(main) = main else {
            // Nothing to copy from. `migrated` stays unset; the next open
            // tries again.
            return Ok(SplitOutcome {
                safety_lost: true,
                dropped_mob: None,
            });
        };
        let paired = main.schema_version()? >= 5 || main.safety_store_id()?.is_some();
        // If another engine migrated first, this finds out inside the
        // transaction and carries on as for a migrated store.
        if let Copied::Done(dropped_mob) = copy_into_new(safety, main, paired, now)? {
            stop(SplitStep::KeysCopied)?;
            main.finish_safety_split(store_id(safety)?)?;
            stop(SplitStep::MainTidied)?;
            return Ok(SplitOutcome {
                safety_lost: paired,
                dropped_mob,
            });
        }
        return pair_main(safety, Some(main));
    }
    pair_main(safety, main)
}

/// The safety store is migrated: main only gets tidied and paired.
fn pair_main(safety: &SafetyStore, main: Option<&mut Store>) -> Result<SplitOutcome> {
    let Some(main) = main else {
        return Ok(SplitOutcome {
            safety_lost: false,
            dropped_mob: None,
        });
    };
    let id = store_id(safety)?;
    let ids_differed = main.safety_store_id()?.is_some_and(|other| other != id);
    if ids_differed {
        eprintln!(
            "dhruva: the data file was paired with another safety file; the safety file wins"
        );
    }
    main.finish_safety_split(id)?;
    Ok(SplitOutcome {
        // Set by the engine that saw the loss, until its MOB is cleared.
        safety_lost: safety.meta(META_LOST)?.is_some(),
        dropped_mob: None,
    })
}

enum Copied {
    /// Copied; holds main's `mob` text if the safety file's own `mob` won.
    Done(Option<String>),
    AlreadyMigrated,
}

/// One IMMEDIATE safety transaction: re-check `migrated`, copy the keys
/// (unless main is already paired, then there is nothing to trust), keep or
/// set the store id, set `migrated`.
fn copy_into_new(
    safety: &mut SafetyStore,
    main: &Store,
    paired: bool,
    now: DateTime<Utc>,
) -> Result<Copied> {
    let tx = safety.tx()?;
    let migrated: Option<String> = tx
        .query_row("SELECT value FROM meta WHERE key = 'migrated'", [], |r| {
            r.get(0)
        })
        .optional()?;
    if migrated.is_some() {
        return Ok(Copied::AlreadyMigrated);
    }
    let mut dropped_mob = None;
    if !paired {
        for (k, v) in main.safety_keys()? {
            if k == KEY_MOB {
                let there: Option<String> = tx
                    .query_row("SELECT value FROM state WHERE key = ?1", [KEY_MOB], |r| {
                        r.get(0)
                    })
                    .optional()?;
                if there.is_some_and(|t| t != v) {
                    dropped_mob = Some(v.clone());
                }
            }
            // A key already here was written by this run, while main was not
            // yet open: it is newer than main's, so it stays.
            tx.execute(
                "INSERT INTO state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO NOTHING",
                params![k, v],
            )?;
        }
    }
    if let Some(json) = &dropped_mob {
        // Kept, never overwritten: the first free `mob_unreadable*` key.
        let keys = std::iter::once(KEY_MOB_UNREADABLE.to_string())
            .chain((2..=99).map(|n| format!("{KEY_MOB_UNREADABLE}_{n}")));
        for key in keys {
            let there: Option<String> = tx
                .query_row("SELECT value FROM state WHERE key = ?1", [&key], |r| {
                    r.get(0)
                })
                .optional()?;
            match there {
                None => {
                    tx.execute(
                        "INSERT INTO state (key, value) VALUES (?1, ?2)",
                        params![key, json],
                    )?;
                    break;
                }
                Some(t) if &t == json => break,
                Some(_) => {}
            }
        }
    }
    tx.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES ('store_id', ?1)",
        params![Uuid::new_v4().to_string()],
    )?;
    let stamp = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    tx.execute(
        "INSERT INTO meta (key, value) VALUES ('migrated', ?1)",
        params![stamp],
    )?;
    if paired {
        // The loss is written in the same transaction that ends the "new"
        // state: an engine that opens after it, or whose own split loses
        // the race, still finds the loss and sounds.
        tx.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)",
            params![META_LOST, stamp],
        )?;
    }
    tx.commit()?;
    Ok(Copied::Done(dropped_mob))
}

fn store_id(safety: &SafetyStore) -> Result<Uuid> {
    let text = safety
        .meta("store_id")?
        .ok_or_else(|| EngineError::Store("safety file has no store id".into()))?;
    Uuid::parse_str(&text).map_err(|e| EngineError::Store(format!("bad safety store id: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety_store::SAFETY_FILE;
    use rusqlite::Connection;
    use std::path::Path;

    const MAIN_FILE: &str = "dhruva.sqlite";

    /// The five safety keys, with values that are not plain text.
    const KEYS: [(&str, &str); 5] = [
        ("anchor", r#"{"armed":true,"radius_m":35.0}"#),
        ("boat_gps", "true"),
        ("mob", r#"{"lat":10.5,"lon":80.25}"#),
        ("mob_unreadable", "{old"),
        ("mob_unreadable_2", "{older \u{2693}"),
    ];

    /// A v4 main file holding the safety keys and two other settings.
    fn v4_folder() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join(MAIN_FILE)).unwrap();
        for (k, v) in KEYS {
            s.set_setting(k, v).unwrap();
        }
        s.set_setting("s52", "{\"mode\":\"day\"}").unwrap();
        s.set_setting("variation", "-1.5").unwrap();
        d
    }

    fn open_both(dir: &Path) -> (SafetyStore, Store) {
        let safety = SafetyStore::open(&dir.join(SAFETY_FILE)).unwrap_or_else(|_| panic!("safety"));
        let main = Store::open(&dir.join(MAIN_FILE)).unwrap();
        (safety, main)
    }

    fn now() -> DateTime<Utc> {
        "2026-12-22T10:00:00Z".parse().unwrap()
    }

    /// Every row of a table, sorted, as `key=value` text.
    fn dump(path: &Path, table: &str) -> Vec<String> {
        let c = Connection::open(path).unwrap();
        let mut stmt = c
            .prepare(&format!("SELECT key, value FROM {table} ORDER BY key"))
            .unwrap();
        stmt.query_map([], |r| {
            Ok(format!(
                "{}={}",
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?
            ))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
    }

    #[test]
    fn v4_keys_move_to_safety() {
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        let out = split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert!(!out.safety_lost);
        for (k, v) in KEYS {
            assert_eq!(safety.get(k).unwrap().as_deref(), Some(v), "{k}");
            assert_eq!(main.get_setting(k).unwrap(), None, "{k} left in main");
        }
        assert_eq!(
            main.get_setting("s52").unwrap().as_deref(),
            Some("{\"mode\":\"day\"}")
        );
        assert_eq!(
            main.get_setting("variation").unwrap().as_deref(),
            Some("-1.5")
        );
        assert_eq!(main.schema_version().unwrap(), 5);
        let id = safety.meta("store_id").unwrap().unwrap();
        assert_eq!(main.safety_store_id().unwrap(), Some(id.parse().unwrap()));
        assert_eq!(
            safety.meta("migrated").unwrap().as_deref(),
            Some("2026-12-22T10:00:00Z")
        );
        assert!(!safety.is_new().unwrap());
    }

    #[test]
    fn unreadable_mob_copied_unchanged() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join(MAIN_FILE)).unwrap();
        s.set_setting("mob", "{not json").unwrap();
        drop(s);
        let (mut safety, mut main) = open_both(d.path());
        split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert_eq!(safety.get("mob").unwrap().as_deref(), Some("{not json"));
    }

    #[test]
    fn stop_after_keys_copied_then_rerun() {
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        let r = split(
            &mut safety,
            Some(&mut main),
            now(),
            Some(SplitStep::KeysCopied),
        );
        assert!(matches!(r, Err(EngineError::Store(m)) if m == "stopped for a test"));
        assert_eq!(main.schema_version().unwrap(), 4);
        assert_eq!(main.safety_keys().unwrap().len(), 5);
        let before = dump(&d.path().join(SAFETY_FILE), "state");
        assert_eq!(before.len(), 5);
        split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert_eq!(dump(&d.path().join(SAFETY_FILE), "state"), before);
        assert!(main.safety_keys().unwrap().is_empty());
        assert_eq!(main.schema_version().unwrap(), 5);
    }

    #[test]
    fn stop_after_main_tidied_then_rerun() {
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        let r = split(
            &mut safety,
            Some(&mut main),
            now(),
            Some(SplitStep::MainTidied),
        );
        assert!(r.is_err());
        assert_eq!(main.schema_version().unwrap(), 5);
        split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert_eq!(dump(&d.path().join(SAFETY_FILE), "state").len(), 5);
    }

    #[test]
    fn rerun_ten_times_is_stable() {
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        let dumps = |d: &Path| {
            (
                dump(&d.join(SAFETY_FILE), "state"),
                dump(&d.join(SAFETY_FILE), "meta"),
                dump(&d.join(MAIN_FILE), "settings"),
            )
        };
        split(&mut safety, Some(&mut main), now(), None).unwrap();
        let first = dumps(d.path());
        assert_eq!(first.0.len(), 5);
        for i in 0..10 {
            let later = now() + chrono::Duration::seconds(i + 1);
            split(&mut safety, Some(&mut main), later, None).unwrap();
            assert_eq!(dumps(d.path()), first, "run {i}");
        }
    }

    #[test]
    fn loss_is_recorded_with_the_copy_and_found_by_a_later_split() {
        // Main is paired with a safety store that is gone.
        let d = v4_folder();
        {
            let (mut safety, mut main) = open_both(d.path());
            split(&mut safety, Some(&mut main), now(), None).unwrap();
        }
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", d.path().join(SAFETY_FILE).display()));
        }
        let (mut safety, mut main) = open_both(d.path());
        let out = split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert!(out.safety_lost);
        assert_eq!(
            safety.meta(META_LOST).unwrap().as_deref(),
            Some("2026-12-22T10:00:00Z")
        );
        // Every later split still says so, until the marker is deleted.
        let later = split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert!(later.safety_lost);
        safety.delete_meta(META_LOST).unwrap();
        let after = split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert!(!after.safety_lost);
    }

    #[test]
    fn a_plain_migration_leaves_no_loss_marker() {
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        let out = split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert!(!out.safety_lost);
        assert_eq!(safety.meta(META_LOST).unwrap(), None);
    }

    #[test]
    fn two_engines_migrate_once() {
        for round in 0..5 {
            let d = v4_folder();
            let n = 8;
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(n));
            let handles: Vec<_> = (0..n)
                .map(|i| {
                    let (b, dir) = (barrier.clone(), d.path().to_path_buf());
                    std::thread::spawn(move || {
                        let (mut safety, mut main) = open_both(&dir);
                        b.wait();
                        // Each engine has its own clock.
                        let t = now() + chrono::Duration::seconds(i as i64);
                        // The engine splits with the open wait (5 s), not the
                        // 250 ms write wait: eight at once on a busy disk
                        // would otherwise fail by timing alone.
                        let lost = safety
                            .with_open_wait(|s| split(s, Some(&mut main), t, None))
                            .unwrap()
                            .map(|o| o.safety_lost)
                            .unwrap();
                        // Read straight after this engine's own split.
                        (lost, safety.meta("migrated").unwrap())
                    })
                })
                .collect();
            let mut seen = Vec::new();
            for h in handles {
                let (lost, migrated) = h.join().unwrap();
                assert!(!lost, "round {round}");
                seen.push(migrated.expect("migrated is set after a split"));
            }
            assert!(
                seen.iter().all(|m| *m == seen[0]),
                "round {round}: engines saw different times: {seen:?}"
            );
            let meta = dump(&d.path().join(SAFETY_FILE), "meta");
            let migrated: Vec<_> = meta.iter().filter(|m| m.starts_with("migrated=")).collect();
            assert_eq!(migrated.len(), 1);
            // The first copy's time stays: later engines do not rewrite it.
            let (mut safety, mut main) = open_both(d.path());
            split(
                &mut safety,
                Some(&mut main),
                now() + chrono::Duration::hours(1),
                None,
            )
            .unwrap();
            assert_eq!(dump(&d.path().join(SAFETY_FILE), "meta"), meta);
            let state = dump(&d.path().join(SAFETY_FILE), "state");
            assert_eq!(state.len(), 5, "round {round}");
            for (k, v) in KEYS {
                assert!(state.contains(&format!("{k}={v}")), "{k}");
            }
        }
    }

    #[test]
    fn old_main_keys_ignored_after_split() {
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        split(&mut safety, Some(&mut main), now(), None).unwrap();
        // The user disarms: the safety store has no anchor.
        safety.delete("anchor").unwrap();
        // An old backup of main comes back: version 4, an old armed anchor.
        drop(main);
        let c = Connection::open(d.path().join(MAIN_FILE)).unwrap();
        c.execute(
            "INSERT INTO settings (key, value) VALUES ('anchor', '{\"armed\":true,\"radius_m\":99.0}')",
            [],
        )
        .unwrap();
        c.pragma_update(None, "user_version", 4).unwrap();
        // A real pre-split backup has no pairing either.
        c.execute("DELETE FROM settings WHERE key = 'safety_store_id'", [])
            .unwrap();
        drop(c);
        let mut main = Store::open(&d.path().join(MAIN_FILE)).unwrap();
        let out = split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert!(!out.safety_lost);
        assert_eq!(safety.get("anchor").unwrap(), None, "not brought back");
        assert_eq!(main.get_setting("anchor").unwrap(), None, "deleted");
        assert_eq!(main.schema_version().unwrap(), 5);
    }

    #[test]
    fn paired_main_with_new_safety_is_lost() {
        let d = v4_folder();
        {
            let (mut safety, mut main) = open_both(d.path());
            split(&mut safety, Some(&mut main), now(), None).unwrap();
        }
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(d.path().join(format!("{SAFETY_FILE}{suffix}")));
        }
        let (mut safety, mut main) = open_both(d.path());
        assert!(safety.is_new().unwrap());
        let out = split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert!(out.safety_lost);
        assert!(!safety.is_new().unwrap());
        let id: Uuid = safety.meta("store_id").unwrap().unwrap().parse().unwrap();
        assert_eq!(main.safety_store_id().unwrap(), Some(id));
        assert!(dump(&d.path().join(SAFETY_FILE), "state").is_empty());
    }

    #[test]
    fn paired_main_with_leftover_keys_is_lost_and_keys_not_copied() {
        // A v5 main that still has a safety key (a restored backup).
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        main.finish_safety_split(Uuid::new_v4()).unwrap();
        main.set_setting("anchor", "{\"armed\":true}").unwrap();
        let out = split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert!(out.safety_lost);
        assert_eq!(safety.get("anchor").unwrap(), None);
        assert_eq!(main.get_setting("anchor").unwrap(), None);
    }

    #[test]
    fn unavailable_main_leaves_safety_new() {
        let d = tempfile::tempdir().unwrap();
        let mut safety =
            SafetyStore::open(&d.path().join(SAFETY_FILE)).unwrap_or_else(|_| panic!());
        let out = split(&mut safety, None, now(), None).unwrap();
        assert!(out.safety_lost);
        assert!(safety.is_new().unwrap());
        assert_eq!(safety.meta("migrated").unwrap(), None);
        assert!(dump(&d.path().join(SAFETY_FILE), "state").is_empty());
    }

    #[test]
    fn migrated_with_unavailable_main_does_nothing() {
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        split(&mut safety, Some(&mut main), now(), None).unwrap();
        let before = dump(&d.path().join(SAFETY_FILE), "meta");
        let out = split(&mut safety, None, now(), None).unwrap();
        assert!(!out.safety_lost);
        assert_eq!(dump(&d.path().join(SAFETY_FILE), "meta"), before);
    }

    #[test]
    fn different_ids_are_reported_and_main_is_repaired() {
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        split(&mut safety, Some(&mut main), now(), None).unwrap();
        let other = Uuid::new_v4();
        main.finish_safety_split(other).unwrap();
        let out = split(&mut safety, Some(&mut main), now(), None).unwrap();
        assert!(!out.safety_lost);
        let id: Uuid = safety.meta("store_id").unwrap().unwrap().parse().unwrap();
        assert_eq!(main.safety_store_id().unwrap(), Some(id));
    }

    #[test]
    fn unreadable_meta_never_copies_keys() {
        let d = v4_folder();
        let (mut safety, mut main) = open_both(d.path());
        Connection::open(d.path().join(SAFETY_FILE))
            .unwrap()
            .execute_batch("DROP TABLE meta")
            .unwrap();
        let r = split(&mut safety, Some(&mut main), now(), None);
        assert!(r.is_err());
        assert_eq!(main.safety_keys().unwrap().len(), 5, "main untouched");
        assert_eq!(main.schema_version().unwrap(), 4);
        assert_eq!(dump_state_len(d.path()), 0);
    }

    fn dump_state_len(dir: &Path) -> usize {
        dump(&dir.join(SAFETY_FILE), "state").len()
    }
}
