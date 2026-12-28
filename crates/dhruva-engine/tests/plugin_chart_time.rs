// SPDX-License-Identifier: GPL-3.0-or-later
//! Chart time and time events (weather plan, Task B2): the stored chart time,
//! the time bar's steps, `time-guest` events (coalesced chart time, field
//! replaced and dropped for readers) and the load problem for a plugin that
//! asks for them without the export.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/layers_rig.rs"]
mod rig;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::fields::{Budget, FieldNoticeKind, FieldStore};
use dhruva_engine::plugins::{ChartTime, PluginCode, PluginEvent, PluginHooks, PluginState};
use dhruva_engine::{Engine, EngineEvent, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::FakeHost;
use rig::*;
use tempfile::TempDir;

const HOUR: i64 = 3_600_000;

fn now_ms(r: &Rig) -> i64 {
    r.clock.now().timestamp_millis()
}

/// A host that has loaded each plugin, offering what it wants.
fn up_wants(r: &Rig, specs: &[(&str, Vec<EventKind>)], layers: &[(&str, &str)]) -> FakeHost {
    let h = r.hosts.recv_timeout(WAIT).expect("a host was launched");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    load_all(&h, r, specs, layers);
    h
}

/// Answer the `Load` of each plugin.
fn load_all(h: &FakeHost, r: &Rig, specs: &[(&str, Vec<EventKind>)], layers: &[(&str, &str)]) {
    for _ in specs {
        let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
            panic!("no load")
        };
        // The plugins load in any order: each gets what it asked for.
        let (_, wants) = specs
            .iter()
            .find(|(id, _)| *id == plugin.0)
            .expect("a plugin of the test");
        let mut offers = offers_layers(layers);
        offers.wants = wants.clone();
        h.send(&FromHost::Loaded {
            plugin,
            offers,
            compiled: None,
            tools: Vec::new(),
        });
    }
    for (id, _) in specs {
        wait_until(&format!("{id} running"), || {
            r.state(id) == Some(PluginState::Running)
        });
    }
}

/// The time events sent to `plugin` so far, with their call ids.
fn time_calls(h: &FakeHost, plugin: &str) -> Vec<(CallId, TimeEvent)> {
    h.all()
        .into_iter()
        .filter_map(|m| match m {
            ToHost::Call {
                id,
                plugin: p,
                call: Call::TimeEvent(e),
            } if p.0 == plugin => Some((id, e)),
            _ => None,
        })
        .collect()
}

/// The next time event for `plugin`, left unanswered (the plugin is busy).
fn take_time_event(h: &FakeHost, plugin: &str) -> (CallId, TimeEvent) {
    let Some(ToHost::Call {
        id,
        call: Call::TimeEvent(e),
        ..
    }) = h.wait_for(
        WAIT,
        |m| matches!(m, ToHost::Call { plugin: p, call: Call::TimeEvent(_), .. } if p.0 == plugin),
    )
    else {
        panic!("no time event for {plugin}")
    };
    (id, e)
}

/// The next time event for `plugin`, which is answered "done".
fn next_time_event(h: &FakeHost, plugin: &str) -> TimeEvent {
    let (id, e) = take_time_event(h, plugin);
    h.send(&FromHost::CallDone {
        id,
        result: Ok(CallOutput::Done),
    });
    e
}

/// The next one that names a field (`FieldsChanged` may come in between).
fn next_named_event(h: &FakeHost, plugin: &str) -> TimeEvent {
    loop {
        let e = next_time_event(h, plugin);
        if e != TimeEvent::FieldsChanged {
            return e;
        }
    }
}

fn field_head(dataset: &str, steps: usize, replaces: Option<String>) -> FieldHead {
    FieldHead {
        replaces,
        meta: FieldMeta {
            dataset: dataset.into(),
            quantity: FieldQuantity::PressureMslPa,
            level: FieldLevel::Surface,
            part: 0,
            run_time_ms: 0,
            valid_times_ms: (0..steps as i64).map(|i| i * HOUR).collect(),
            source: "test model".into(),
        },
        area: Bbox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 10.0,
            east_deg: 10.0,
        },
        columns: 3,
        rows: 3,
    }
}

/// Publish (or, with `replaces`, replace) a small field over the protocol.
fn send_field(
    r: &Rig,
    h: &FakeHost,
    plugin: &str,
    dataset: &str,
    steps: usize,
    replaces: Option<String>,
) -> Result<String, HostError> {
    r.ask(
        h,
        plugin,
        Request::FieldPart(FieldPart {
            upload: 0,
            seq: 0,
            head: Some(field_head(dataset, steps, replaces)),
            values_le: floats_to_le(&vec![1.0; 9 * steps]),
        }),
    )?;
    match r.ask(
        h,
        plugin,
        Request::FieldCommit {
            upload: 0,
            parts: 1,
        },
    )? {
        Reply::FieldId(id) => Ok(id),
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------------------- the stored time

#[test]
fn default_is_now() {
    let r = Rig::new(vec![plug(A)]);
    let _h = up_wants(&r, &[(A, vec![])], &[(RING, "Ring")]);
    assert_eq!(
        r.engine.chart_time(),
        ChartTime {
            utc_ms: now_ms(&r),
            is_now: true
        }
    );
    // "Now" moves with the clock.
    r.clock.advance(90);
    assert_eq!(r.engine.chart_time().utc_ms, now_ms(&r));
    assert!(r.engine.chart_time().is_now);
}

#[test]
fn set_then_now() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_wants(&r, &[(A, vec![])], &[(RING, "Ring")]);
    let now = now_ms(&r);
    // One dot shown from an hour on for an hour: what a call that is given
    // no time shows follows the stored chart time.
    r.set_timed_layer(
        &h,
        A,
        RING,
        vec![(dot(5.0, 5.0), now + HOUR, now + 2 * HOUR)],
    )
    .unwrap();
    let state = |r: &Rig| r.engine.plugin_layers()[0].time_state;
    let (x, y, _, _) = tile_at(5.0, 5.0, 6);
    assert_eq!(state(&r), 0);
    assert!(r.tile(A, RING, 6, x, y).is_none(), "nothing at now");

    let t = now + HOUR + HOUR / 2;
    r.engine.set_chart_time(Some(t));
    assert_eq!(
        r.engine.chart_time(),
        ChartTime {
            utc_ms: t,
            is_now: false
        }
    );
    assert_eq!(state(&r), 1, "plugin_layers_at(None) reads the chart time");
    assert!(r.tile(A, RING, 6, x, y).is_some(), "the tile too");
    // An explicit time still wins.
    assert_eq!(r.engine.plugin_layers_at(Some(now))[0].time_state, 0);
    // The clock moving does not move a chosen time.
    r.clock.advance(60);
    assert_eq!(r.engine.chart_time().utc_ms, t);

    r.engine.set_chart_time(None);
    let c = r.engine.chart_time();
    assert!(c.is_now);
    assert_eq!(c.utc_ms, now_ms(&r));
    assert_eq!(state(&r), 0);
    assert!(r.tile(A, RING, 6, x, y).is_none());
}

#[test]
fn steps_are_union_of_shown_fields_and_timed_layers() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = up_wants(&r, &[(A, vec![]), (B, vec![])], &[(RING, "Ring")]);
    assert!(r.engine.chart_time_steps().is_empty());
    let now = now_ms(&r);
    let at = |k: i64| now + k * HOUR;
    // A timed layer: at(1), at(3). A field of 3 steps (0, 1h, 2h) and a
    // second of 4 (0, 1h, 2h, 3h) from another plugin.
    r.set_timed_layer(
        &h,
        A,
        RING,
        vec![(dot(1.0, 1.0), at(3), at(4)), (dot(2.0, 2.0), at(1), at(2))],
    )
    .unwrap();
    assert_eq!(r.engine.chart_time_steps(), [at(1), at(3)]);
    let f1 = send_field(&r, &h, A, "run-a", 3, None).unwrap();
    send_field(&r, &h, B, "run-b", 4, None).unwrap();
    // A field layer starts off, so it adds nothing yet.
    assert_eq!(r.engine.chart_time_steps(), [at(1), at(3)]);
    for l in r.engine.field_layers() {
        r.engine.set_field_layer(&l.id, true, l.look).unwrap();
    }
    let mut want = vec![0, HOUR, 2 * HOUR, 3 * HOUR, at(1), at(3)];
    want.sort_unstable();
    assert_eq!(r.engine.chart_time_steps(), want, "sorted, each once");
    assert_eq!(
        r.engine.chart_time_steps().len(),
        want.len(),
        "no duplicates"
    );
    // A layer that is off adds nothing; a field that is removed neither.
    r.engine.set_plugin_layer(A, RING, false, 1.0).unwrap();
    assert_eq!(
        r.engine.chart_time_steps(),
        [0, HOUR, 2 * HOUR, 3 * HOUR],
        "{:?}",
        r.engine.chart_time_steps()
    );
    r.ask(&h, A, Request::FieldRemove(f1)).unwrap();
    assert_eq!(r.engine.chart_time_steps(), [0, HOUR, 2 * HOUR, 3 * HOUR]);
}

#[test]
fn steps_only_from_layers_on() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = up_wants(&r, &[(A, vec![]), (B, vec![])], &[]);
    // Two fields: 3 steps (0 to 2 h) from A, 4 (0 to 3 h) from B.
    send_field(&r, &h, A, "run-a", 3, None).unwrap();
    send_field(&r, &h, B, "run-b", 4, None).unwrap();
    let layers = r.engine.field_layers();
    assert_eq!(layers.len(), 2);
    assert!(layers.iter().all(|l| !l.on), "a new field layer is off");
    assert!(r.engine.chart_time_steps().is_empty());
    let of = |plugin: &str| layers.iter().find(|l| l.publisher == plugin).unwrap();
    let (a, b) = (of(A).clone(), of(B).clone());
    // B on: its four steps.
    r.engine.set_field_layer(&b.id, true, b.look).unwrap();
    assert_eq!(r.engine.chart_time_steps(), [0, HOUR, 2 * HOUR, 3 * HOUR]);
    // A on as well adds nothing new; B off leaves A's three.
    r.engine.set_field_layer(&a.id, true, a.look).unwrap();
    r.engine.set_field_layer(&b.id, false, b.look).unwrap();
    assert_eq!(r.engine.chart_time_steps(), [0, HOUR, 2 * HOUR]);
    r.engine.set_field_layer(&a.id, false, a.look).unwrap();
    assert!(r.engine.chart_time_steps().is_empty());
}

/// The chart time is read from the shared value, not from a command that
/// can be lost (the control queue was full): a plugin that starts later is
/// still told the current time.
#[test]
fn a_plugin_that_starts_is_told_the_current_chart_time_even_if_the_command_was_lost() {
    let mut off = plug(A);
    off.on = false;
    let r = Rig::new(vec![off]);
    // The value is set, the command to the supervisor never arrives.
    r.engine
        .plugin_test_set_chart_time_without_command(Some(777));
    r.engine.plugin_turn_on(A).unwrap();
    let h = up_wants(&r, &[(A, vec![EventKind::ChartTime])], &[]);
    assert_eq!(next_time_event(&h, A), TimeEvent::ChartTimeChanged(777));
}

/// The wake-up alone makes a running plugin hear the shared value.
#[test]
fn the_next_wake_up_sends_a_running_plugin_the_shared_value_not_a_stale_one() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_wants(&r, &[(A, vec![EventKind::ChartTime])], &[]);
    r.engine.set_chart_time(Some(1000));
    assert_eq!(next_time_event(&h, A), TimeEvent::ChartTimeChanged(1000));
    // A later change whose command was lost, then a bare wake-up.
    r.engine
        .plugin_test_set_chart_time_without_command(Some(2000));
    r.engine.plugin_test_wake_chart_time();
    assert_eq!(next_time_event(&h, A), TimeEvent::ChartTimeChanged(2000));
    r.engine.plugin_test_set_chart_time_without_command(None);
    r.engine.plugin_test_wake_chart_time();
    assert_eq!(next_time_event(&h, A), TimeEvent::ChartTimeNow);
}

// ---------------------------------------------------------------- events

#[test]
fn event_sent_only_to_wanting_plugins_and_coalesced() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = up_wants(
        &r,
        &[(A, vec![EventKind::ChartTime]), (B, vec![EventKind::Fix])],
        &[],
    );
    r.engine.set_chart_time(Some(1000));
    r.engine.plugins_barrier();
    let first = h
        .wait_for(WAIT, |m| {
            matches!(
                m,
                ToHost::Call {
                    call: Call::TimeEvent(_),
                    ..
                }
            )
        })
        .expect("A is told");
    let ToHost::Call { id, plugin, call } = first else {
        unreachable!()
    };
    assert_eq!(plugin.0, A);
    assert_eq!(call, Call::TimeEvent(TimeEvent::ChartTimeChanged(1000)));

    // A is busy with the first call. The person moves the bar a lot; only
    // the latest matters, and it is sent once A is free.
    for t in [2000, 3000] {
        r.engine.set_chart_time(Some(t));
    }
    r.engine.set_chart_time(None);
    r.engine.set_chart_time(Some(4000));
    r.engine.plugins_barrier();
    assert_eq!(time_calls(&h, A).len(), 1, "nothing is sent while busy");
    h.send(&FromHost::CallDone {
        id,
        result: Ok(CallOutput::Done),
    });
    assert_eq!(next_time_event(&h, A), TimeEvent::ChartTimeChanged(4000));

    // Back to "now" last: it is "now" that is sent.
    r.engine.set_chart_time(Some(5000));
    let (busy, e) = take_time_event(&h, A);
    assert_eq!(e, TimeEvent::ChartTimeChanged(5000));
    r.engine.set_chart_time(Some(6000));
    r.engine.set_chart_time(None);
    r.engine.plugins_barrier();
    h.send(&FromHost::CallDone {
        id: busy,
        result: Ok(CallOutput::Done),
    });
    assert_eq!(next_time_event(&h, A), TimeEvent::ChartTimeNow);
    r.engine.plugins_barrier();
    assert_eq!(
        time_calls(&h, A).len(),
        4,
        "1000, 4000, 5000 and now; nothing in between: {:?}",
        time_calls(&h, A)
    );
    assert!(time_calls(&h, B).is_empty(), "B did not ask for chart time");
}

#[test]
fn reader_told_when_field_replaced_or_dropped() {
    let mut reader = plug(B);
    reader.granted = vec![Permission::FieldsRead];
    let r = Rig::new(vec![plug(A), reader, plug(C)]);
    let h = up_wants(
        &r,
        &[
            (A, vec![EventKind::FieldsChanged]),
            (B, vec![EventKind::FieldsChanged]),
            (C, vec![EventKind::FieldsChanged]),
        ],
        &[],
    );
    let id = send_field(&r, &h, A, "run-a", 2, None).unwrap();
    // B may read fields, so it hears of the new one; C may not.
    assert_eq!(next_time_event(&h, B), TimeEvent::FieldsChanged);
    // B reads A's field (a sample counts as reading); C never does.
    r.ask(
        &h,
        B,
        Request::FieldsSample {
            ids: vec![id.clone()],
            points: vec![pt(5.0, 5.0)],
            time_ms: 0,
        },
    )
    .unwrap();

    // A replaces it: the reader hears, the owner (who did it) does not, and
    // a plugin that never read it does not either.
    send_field(&r, &h, A, "run-a", 2, Some(id.clone())).unwrap();
    assert_eq!(
        next_named_event(&h, B),
        TimeEvent::FieldReplaced(id.clone())
    );
    // Then A removes it: the reader hears again, in order.
    r.ask(&h, A, Request::FieldRemove(id.clone())).unwrap();
    assert_eq!(next_named_event(&h, B), TimeEvent::FieldDropped(id.clone()));
    r.engine.plugins_barrier();
    assert!(time_calls(&h, A).is_empty(), "the owner did it itself");
    assert!(time_calls(&h, C).is_empty(), "C never read it");
    let named = time_calls(&h, B)
        .into_iter()
        .filter(|(_, e)| *e != TimeEvent::FieldsChanged)
        .count();
    assert_eq!(named, 2);
}

/// A plugin that may read fields.
fn reader(id: &str) -> InstalledPlugin {
    let mut p = plug(id);
    p.granted = vec![Permission::FieldsRead];
    p
}

const FIELDS: EventKind = EventKind::FieldsChanged;

fn app_events(rx: &std::sync::mpsc::Receiver<EngineEvent>) -> usize {
    rx.try_iter()
        .filter(|e| matches!(e, EngineEvent::Plugins(PluginEvent::FieldsChanged)))
        .count()
}

/// Wait until the supervisor has heard of every field change `plugin` made.
/// The plugin gets its answer a moment before that; its field calls run one
/// at a time, so the answer to one more says that the last is over. (Skips
/// what the host was sent meanwhile: count with `time_calls`.)
fn settle(r: &Rig, h: &FakeHost, plugin: &str) {
    let _ = r.ask(h, plugin, Request::FieldAbort { upload: 99 });
    r.engine.plugins_barrier();
}

fn advance_ms(r: &Rig, ms: u64) {
    r.time.advance(Duration::from_millis(ms));
    r.engine.plugins_barrier();
}

#[test]
fn the_app_hears_when_a_field_is_published_replaced_removed_or_evicted() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_wants(&r, &[(A, vec![])], &[]);
    let rx = r.engine.subscribe();
    let heard = |what: &str| {
        advance_ms(&r, 250);
        assert_eq!(app_events(&rx), 1, "{what}");
        advance_ms(&r, 250);
        assert_eq!(app_events(&rx), 0, "{what}: once");
    };
    let id = send_field(&r, &h, A, "run-a", 2, None).unwrap();
    settle(&r, &h, A);
    heard("published");
    send_field(&r, &h, A, "run-a", 2, Some(id.clone())).unwrap();
    settle(&r, &h, A);
    heard("replaced");
    r.ask(&h, A, Request::FieldRemove(id)).unwrap();
    settle(&r, &h, A);
    heard("removed");
    send_field(&r, &h, A, "run-b", 2, None).unwrap();
    settle(&r, &h, A);
    heard("published");
    r.engine.plugin_set_on(A, false).unwrap();
    heard("gone with its plugin");
    // Six at once are one, or two with the last. (At most four a second.)
    r.engine.plugin_set_on(A, true).unwrap();
    load_all(&h, &r, &[(A, vec![])], &[]);
    for i in 0..6 {
        send_field(&r, &h, A, &format!("run-{i}"), 2, None).unwrap();
    }
    settle(&r, &h, A);
    advance_ms(&r, 250);
    assert!((1..=2).contains(&app_events(&rx)));
}

#[test]
fn an_eviction_is_a_change_by_the_plugin_that_needed_the_room() {
    let d = TempDir::new().unwrap();
    let budget = Budget {
        disk_bytes: 150,
        ram_bytes: 1 << 20,
    };
    let s = FieldStore::new(d.path().join("field-cache"), budget);
    let publish = |plugin: &str, ds: &str| {
        let head = field_head(ds, 1, None);
        let grid = Grid {
            area: head.area,
            columns: 3,
            rows: 3,
            values: vec![1.0; 9],
        };
        s.publish(plugin, head.meta, vec![grid])
    };
    assert!(s.take_changes().is_empty());
    publish("org.a", "one").unwrap();
    assert!(s.has_notices(), "a new field is news, read by nobody");
    assert_eq!(s.take_changes(), ["org.a".to_string()].into());
    assert!(!s.has_notices(), "said once");
    // 36 bytes each: there is room for four.
    for (plugin, ds) in [("org.a", "two"), ("org.b", "one"), ("org.b", "two")] {
        publish(plugin, ds).unwrap();
    }
    s.take_changes();
    publish("org.c", "one").unwrap();
    assert_eq!(s.field_count(), 4, "one of org.a's went");
    assert_eq!(s.take_changes(), ["org.c".to_string()].into());
}

#[test]
fn the_app_hears_when_a_field_layer_is_switched_or_changes_look() {
    let r = Rig::new(vec![plug(A)]);
    let h = up_wants(&r, &[(A, vec![])], &[]);
    send_field(&r, &h, A, "run-a", 2, None).unwrap();
    settle(&r, &h, A);
    advance_ms(&r, 500);
    let rx = r.engine.subscribe();
    let l = r.engine.field_layers().remove(0);
    r.engine.set_field_layer(&l.id, true, l.look).unwrap();
    advance_ms(&r, 250);
    assert_eq!(app_events(&rx), 1);
    // Refused: nothing changed.
    assert!(r.engine.set_field_layer("nope", true, l.look).is_err());
    advance_ms(&r, 250);
    assert_eq!(app_events(&rx), 0);
}

/// The plugin half of issue 197: a new forecast run is a new field, and
/// `field-replaced` only names fields the plugin has read.
#[test]
fn a_plugin_that_never_read_a_field_hears_of_a_new_dataset() {
    let r = Rig::new(vec![plug(A), reader(B)]);
    let h = up_wants(&r, &[(A, vec![]), (B, vec![FIELDS])], &[]);
    send_field(&r, &h, A, "run-06z", 2, None).unwrap();
    assert_eq!(next_time_event(&h, B), TimeEvent::FieldsChanged);
    advance_ms(&r, 1_000);
    let id = send_field(&r, &h, A, "run-12z", 2, None).unwrap();
    assert_eq!(next_time_event(&h, B), TimeEvent::FieldsChanged);
    advance_ms(&r, 1_000);
    r.ask(&h, A, Request::FieldRemove(id)).unwrap();
    assert_eq!(next_time_event(&h, B), TimeEvent::FieldsChanged);
}

/// What arrives while a plugin loads may be missing from the list it read in
/// `init`.
#[test]
fn a_change_while_a_plugin_starts_is_not_missed() {
    let mut off = reader(B);
    off.on = false;
    let r = Rig::new(vec![plug(A), off]);
    let h = up_wants(&r, &[(A, vec![])], &[]);
    r.engine.plugin_turn_on(B).unwrap();
    let is_load = |m: &ToHost| matches!(m, ToHost::Load { plugin, .. } if plugin.0 == B);
    h.wait_for(WAIT, is_load).expect("load");
    send_field(&r, &h, A, "run-a", 2, None).unwrap();
    settle(&r, &h, A);
    h.send(&FromHost::Loaded {
        plugin: PluginId(B.into()),
        offers: Offers {
            layers: vec![],
            panels: vec![],
            commands: vec![],
            settings_schema: None,
            wants: vec![FIELDS],
        },
        compiled: None,
        tools: Vec::new(),
    });
    assert_eq!(next_time_event(&h, B), TimeEvent::FieldsChanged);
}

#[test]
fn a_plugin_is_not_told_of_its_own_fields() {
    let r = Rig::new(vec![reader(A), reader(B)]);
    let h = up_wants(&r, &[(A, vec![FIELDS]), (B, vec![FIELDS])], &[]);
    let id = send_field(&r, &h, A, "run-a", 2, None).unwrap();
    assert_eq!(next_time_event(&h, B), TimeEvent::FieldsChanged);
    send_field(&r, &h, A, "run-a", 2, Some(id.clone())).unwrap();
    r.ask(&h, A, Request::FieldRemove(id)).unwrap();
    settle(&r, &h, A);
    for _ in 0..3 {
        advance_ms(&r, 1_000);
    }
    assert!(time_calls(&h, A).is_empty());
}

#[test]
fn no_event_without_fields_read_or_without_asking() {
    let r = Rig::new(vec![plug(A), plug(B), reader(C)]);
    // B asks without the permission; C has it and does not ask.
    let h = up_wants(&r, &[(A, vec![]), (B, vec![FIELDS]), (C, vec![])], &[]);
    send_field(&r, &h, A, "run-a", 2, None).unwrap();
    settle(&r, &h, A);
    for _ in 0..3 {
        advance_ms(&r, 1_000);
    }
    assert!(time_calls(&h, B).is_empty());
    assert!(time_calls(&h, C).is_empty());
}

#[test]
fn forty_fields_make_one_waiting_event() {
    let r = Rig::new(vec![plug(A), reader(B)]);
    let wants = vec![FIELDS, EventKind::ChartTime];
    let h = up_wants(&r, &[(A, vec![]), (B, wants)], &[]);
    // B is busy (as it is while its job runs).
    r.engine.set_chart_time(Some(1_000));
    let (busy, _) = take_time_event(&h, B);
    for i in 0..40 {
        send_field(&r, &h, A, &format!("run-{i}"), 2, None).unwrap();
    }
    settle(&r, &h, A);
    advance_ms(&r, 5_000);
    assert_eq!(time_calls(&h, B).len(), 1, "nothing while it is busy");
    h.send(&FromHost::CallDone {
        id: busy,
        result: Ok(CallOutput::Done),
    });
    assert_eq!(next_time_event(&h, B), TimeEvent::FieldsChanged);
    r.engine.plugins_barrier();
    assert_eq!(time_calls(&h, B).len(), 2, "one for all forty");
    // Two more, inside the same second: told when it is over.
    for i in 0..2 {
        send_field(&r, &h, A, &format!("more-{i}"), 2, None).unwrap();
        settle(&r, &h, A);
        advance_ms(&r, 100);
    }
    assert_eq!(time_calls(&h, B).len(), 2);
    advance_ms(&r, 900);
    assert_eq!(next_time_event(&h, B), TimeEvent::FieldsChanged);
    advance_ms(&r, 2_000);
    assert_eq!(time_calls(&h, B).len(), 3);
}

#[test]
fn field_notices_name_what_happened() {
    // The store's side: who is told, and why.
    let d = TempDir::new().unwrap();
    let s = FieldStore::new(
        d.path().join("field-cache"),
        Budget {
            disk_bytes: 1 << 20,
            ram_bytes: 1 << 20,
        },
    );
    let grids = || {
        let head = field_head("ds", 1, None);
        vec![Grid {
            area: head.area,
            columns: 3,
            rows: 3,
            values: vec![1.0; 9],
        }]
    };
    let publish = |plugin: &str, ds: &str| {
        let mut m = field_head(ds, 1, None).meta;
        m.dataset = ds.into();
        s.publish(plugin, m, grids()).unwrap()
    };
    let id = publish("org.a", "one");
    s.sample_for("org.b", true, std::slice::from_ref(&id), &[(5.0, 5.0)], 0)
        .unwrap();
    // Replace: the reader is told it was replaced.
    s.replace("org.a", &id, field_head("one", 1, None).meta, grids())
        .unwrap();
    let n = s.take_notices();
    assert_eq!(n.len(), 1, "{n:?}");
    assert_eq!(
        (n[0].plugin.as_str(), n[0].kind, n[0].field_id.as_str()),
        ("org.b", FieldNoticeKind::Replaced, id.as_str())
    );
    // Remove: the reader hears "removed"; the owner did it.
    s.remove("org.a", &id).unwrap();
    let n = s.take_notices();
    assert_eq!(n.len(), 1, "{n:?}");
    assert_eq!(
        (n[0].plugin.as_str(), n[0].kind),
        ("org.b", FieldNoticeKind::Removed)
    );
    // A dataset removed, and a plugin that goes: the same for readers.
    let id = publish("org.a", "two");
    s.sample_for("org.b", true, std::slice::from_ref(&id), &[(5.0, 5.0)], 0)
        .unwrap();
    s.remove_dataset("org.a", "two").unwrap();
    assert_eq!(s.take_notices().len(), 1);
    let id = publish("org.a", "three");
    s.sample_for("org.b", true, std::slice::from_ref(&id), &[(5.0, 5.0)], 0)
        .unwrap();
    s.remove_plugin("org.a");
    let n = s.take_notices();
    assert_eq!(n.len(), 1, "{n:?}");
    assert_eq!(n[0].kind, FieldNoticeKind::Removed);
    // Nobody read it: nobody is told.
    let id = publish("org.a", "four");
    s.remove("org.a", &id).unwrap();
    assert!(s.take_notices().is_empty());
}

// ---------------------------------------------------------------- real guests

struct WasmCode(Vec<u8>);

impl PluginCode for WasmCode {
    fn wasm(&self, _id: &str) -> std::io::Result<Vec<u8>> {
        Ok(self.0.clone())
    }
}

/// An engine with the real host (in this process) and the real plugin
/// `name`, installed as `A`. What the plugin logs is collected.
fn real_engine(name: &str) -> (TempDir, Engine, Arc<Mutex<Vec<String>>>) {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/plugins/{name}.wasm"));
    let wasm = std::fs::read(&path).unwrap_or_else(|_| {
        panic!("build the test plugins first: scripts/build-plugins.sh ({path:?})")
    });
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    PluginStore::open(&data).unwrap().upsert(&plug(A)).unwrap();
    let mut cfg = common::config(dir.path(), &FakeClock::new());
    cfg.plugin_launcher = Some(Arc::new(dhruva_engine::plugins::InProcessLauncher::new()));
    cfg.plugin_hooks = PluginHooks {
        code: Some(Arc::new(WasmCode(wasm))),
        ..Default::default()
    };
    let e = common::open(cfg);
    let logs = Arc::new(Mutex::new(Vec::new()));
    let sink = logs.clone();
    e.plugin_set_log_sink(Arc::new(move |l: &str| {
        sink.lock().unwrap().push(l.to_string())
    }));
    (dir, e, logs)
}

/// The first compile of a component takes a while in a debug build.
fn wait_slow(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(300);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn state_of(e: &Engine) -> Option<PluginState> {
    e.plugin_states()
        .into_iter()
        .find(|(i, _)| i == A)
        .map(|(_, s)| s)
}

#[test]
fn asking_chart_time_without_export_is_a_load_problem() {
    let (dir, e, _logs) = real_engine("chart-time-no-export");
    wait_slow("the plugin is refused", || {
        matches!(state_of(&e), Some(PluginState::Stopped { .. }))
    });
    let Some(PluginState::Stopped { reason }) = state_of(&e) else {
        unreachable!()
    };
    assert!(
        reason.contains("time-guest") && reason.contains("chart-time"),
        "{reason}"
    );
    // A refused load is a packaging problem, not a fault: no strike.
    let st = PluginStore::open(&dir.path().join("data")).unwrap();
    assert_eq!(st.strikes(A).len(), 0);
}

#[test]
fn a_real_guest_with_the_export_gets_chart_time() {
    let (_dir, e, logs) = real_engine("timed-layer");
    wait_slow("the plugin runs", || {
        state_of(&e) == Some(PluginState::Running)
    });
    let seen = |what: &str| {
        logs.lock()
            .unwrap()
            .iter()
            .any(|l| l.contains(&format!("time-event {what}")))
    };
    e.set_chart_time(Some(1_234_000));
    wait_slow("the guest hears the time", || seen("changed 1234000"));
    e.set_chart_time(None);
    wait_slow("the guest hears now", || seen("now"));
    assert_eq!(state_of(&e), Some(PluginState::Running));
}
