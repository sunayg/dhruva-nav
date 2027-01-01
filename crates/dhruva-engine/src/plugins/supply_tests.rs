// SPDX-License-Identifier: GPL-3.0-or-later

//! The broker's rules, with no plugin and no clock.

use super::*;
use dhruva_plugin_protocol::{Bbox, EffectClass, FieldQuantity};

const A: &str = "org.asker";
const W: &str = "org.supplier";
const Z: &str = "org.zed";

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn want() -> SupplyWant {
    SupplyWant {
        area: Bbox {
            south_deg: 1.0,
            west_deg: 2.0,
            north_deg: 3.0,
            east_deg: 4.0,
        },
        from_ms: 10,
        to_ms: 20,
        quantities: vec![FieldQuantity::WindMps],
    }
}

fn commands() -> Vec<CommandInfo> {
    vec![CommandInfo {
        name: "fetch".into(),
        title: "Fetch".into(),
        effect: EffectClass::Network,
        is_job: true,
        takes_position: false,
    }]
}

fn offer(title: &str) -> SupplyOffer {
    SupplyOffer {
        title: title.into(),
        about: "about".into(),
        ends_ms: 30,
        size_bytes: 40,
        job: "fetch".into(),
        args: vec![("m".into(), Value::Text(title.into()))],
    }
}

fn s(id: &str) -> Supplier {
    Supplier {
        id: id.into(),
        epoch: 1,
    }
}

/// The suppliers there are at `now`, for the asks then to be sent.
fn send(b: &mut Broker, suppliers: &[&str], now: u64) {
    let list: Vec<Supplier> = suppliers.iter().map(|i| s(i)).collect();
    b.send(&list, ms(now));
}

fn ask(b: &mut Broker, suppliers: &[&str], now: u64) -> u64 {
    let id = b.ask(A, 1, &want(), ms(now)).unwrap();
    send(b, suppliers, now);
    id
}

fn answer(b: &mut Broker, who: &str, name: &str, n: u64, titles: &[&str]) -> Result<(), HostError> {
    let offers = titles.iter().map(|t| offer(t)).collect();
    b.answer(who, name, &commands(), n, offers)
}

fn events(b: &mut Broker, who: &str) -> Vec<SupplyEvent> {
    std::iter::from_fn(|| b.next_event(who)).collect()
}

/// How many the offers say did not answer.
fn unanswered(b: &mut Broker) -> (usize, u32) {
    match events(b, A).as_slice() {
        [
            SupplyEvent::Offers {
                offers, unanswered, ..
            },
        ] => (offers.len(), *unanswered),
        other => panic!("not offers: {other:?}"),
    }
}

/// The offers the asker is sent, as (id, title, supplier).
fn offers(b: &mut Broker) -> Vec<(String, String, String)> {
    match events(b, A).as_slice() {
        [SupplyEvent::Offers { offers, .. }] => offers
            .iter()
            .map(|o| (o.id.clone(), o.title.clone(), o.supplier.clone()))
            .collect(),
        other => panic!("not offers: {other:?}"),
    }
}

/// An ask with one supplier that offered "one" and "two", delivered.
fn offered() -> (Broker, u64, Vec<(String, String, String)>) {
    let mut b = Broker::default();
    let n = ask(&mut b, &[W], 0);
    events(&mut b, W);
    answer(&mut b, W, "Supplier", n, &["one", "two"]).unwrap();
    let list = offers(&mut b);
    (b, n, list)
}

/// The same with job 7 running.
fn running() -> (Broker, u64) {
    let (mut b, n, list) = offered();
    let p = b.pick(A, n, &list[0].0).unwrap();
    b.started(A, &p, 7);
    (b, n)
}

fn alive(job: Option<u64>) -> Option<Alive> {
    Some(Alive { epoch: 1, job })
}

#[test]
fn no_supplier_means_empty_offers_at_once() {
    let mut b = Broker::default();
    // The asker is never its own supplier.
    let n = ask(&mut b, &[A], 0);
    assert_eq!(
        events(&mut b, A),
        vec![SupplyEvent::Offers {
            ask: n,
            metered: false,
            unanswered: 0,
            offers: vec![]
        }]
    );
    assert_eq!(b.next_due(), None);
}

#[test]
fn two_suppliers_come_by_name_each_in_its_own_order() {
    let mut b = Broker::default();
    let n = ask(&mut b, &[W, Z], 0);
    assert_eq!(
        events(&mut b, W),
        vec![SupplyEvent::Asked {
            ask: n,
            want: want()
        }]
    );
    events(&mut b, Z);
    // "Alpha" is the id that sorts last: the name decides.
    answer(&mut b, W, "Supplier", n, &["w1", "w2"]).unwrap();
    assert_eq!(events(&mut b, A), vec![], "one has not answered");
    answer(&mut b, Z, "Alpha\n", n, &["z1"]).unwrap();
    let got = offers(&mut b);
    let shown: Vec<(&str, &str)> = got.iter().map(|o| (o.1.as_str(), o.2.as_str())).collect();
    assert_eq!(
        shown,
        [("z1", "Alpha"), ("w1", "Supplier"), ("w2", "Supplier")]
    );
    let mut ids: Vec<&str> = got.iter().map(|o| o.0.as_str()).collect();
    ids.dedup();
    assert_eq!(ids.len(), 3);
}

#[test]
fn after_two_seconds_it_goes_without_the_slow_one() {
    let mut b = Broker::default();
    let n = ask(&mut b, &[W, Z], 100);
    assert_eq!(b.next_due(), Some(ms(2100)));
    answer(&mut b, W, "Supplier", n, &["w1"]).unwrap();
    b.due(ms(2099));
    assert_eq!(events(&mut b, A), vec![]);
    b.due(ms(2100));
    assert_eq!(offers(&mut b).len(), 1);
    assert_eq!(b.next_due(), None);
    // Z was never told, and need not be now.
    assert_eq!(events(&mut b, Z), vec![]);
    // Late: dropped, no error.
    assert_eq!(answer(&mut b, Z, "Zed", n, &["z1"]), Ok(()));
    assert_eq!(events(&mut b, A), vec![]);
}

#[test]
fn a_bad_answer_does_not_count() {
    let mut b = Broker::default();
    let n = ask(&mut b, &[W], 0);
    let bad = [
        answer(
            &mut b,
            W,
            "Supplier",
            n,
            &["1", "2", "3", "4", "5", "6", "7", "8", "9"],
        ),
        answer(&mut b, W, "Supplier", n, &[&"x".repeat(61)]),
        b.answer(W, "Supplier", &[], n, vec![offer("no such job")]),
        // Never asked, and no such ask.
        answer(&mut b, Z, "Zed", n, &["z"]),
        answer(&mut b, W, "Supplier", n + 1, &["w"]),
        answer(&mut b, W, "Supplier", 0, &["w"]),
    ];
    for r in bad {
        assert!(matches!(r, Err(HostError::InvalidInput(_))), "{r:?}");
    }
    assert_eq!(events(&mut b, A), vec![]);
    answer(&mut b, W, "Supplier", n, &["w1"]).unwrap();
    assert_eq!(offers(&mut b).len(), 1);
    // Once per ask.
    assert!(answer(&mut b, W, "Supplier", n, &["w2"]).is_err());
}

#[test]
fn the_list_is_bounded_and_the_text_is_one_line() {
    let mut b = Broker::default();
    let ids: Vec<String> = (0..6).map(|i| format!("org.s{i}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let n = ask(&mut b, &refs, 0);
    for id in &ids {
        let titles = [" a\n\u{202e}b "; 8];
        answer(&mut b, id, id, n, &titles).unwrap();
    }
    let got = offers(&mut b);
    assert_eq!(got.len(), MAX_SUPPLY_LISTED);
    assert!(
        got[0].1.starts_with('a') && !got[0].1.contains(['\n', '\u{202e}']),
        "{:?}",
        got[0].1
    );
}

#[test]
fn a_new_ask_takes_the_old_ones_place() {
    let mut b = Broker::default();
    let first = ask(&mut b, &[W], 0);
    let second = ask(&mut b, &[W], 1000);
    assert_ne!(first, second);
    // Only the new one waits for the supplier.
    assert_eq!(
        events(&mut b, W),
        vec![SupplyEvent::Asked {
            ask: second,
            want: want()
        }]
    );
    // The answer to the old one is dropped.
    assert_eq!(answer(&mut b, W, "Supplier", first, &["old"]), Ok(()));
    assert_eq!(events(&mut b, A), vec![]);
    answer(&mut b, W, "Supplier", second, &["new"]).unwrap();
    assert_eq!(offers(&mut b)[0].1, "new");
}

#[test]
fn a_bad_want_is_invalid_input_and_keeps_the_old_ask() {
    let (mut b, n, list) = offered();
    let mut w = want();
    w.to_ms = w.from_ms;
    assert!(matches!(
        b.ask(A, 1, &w, ms(5000)),
        Err(HostError::InvalidInput(_))
    ));
    assert!(b.pick(A, n, &list[0].0).is_ok());
}

#[test]
fn a_new_ask_leaves_the_old_job_running_and_unheard() {
    let (mut b, n) = running();
    ask(&mut b, &[], 5000);
    events(&mut b, A);
    b.progress(W, 7, None, "on");
    b.ended(W, 7, Ok(()));
    assert_eq!(events(&mut b, A), vec![]);
    assert!(b.cancel(A, n).is_err());
}

#[test]
fn get_needs_the_live_ask_delivered_offers_and_no_job_of_its_own() {
    let mut b = Broker::default();
    let n = ask(&mut b, &[W], 0);
    answer(&mut b, W, "Supplier", n, &["one"]).unwrap();
    // Made, but not with the asker yet.
    assert!(matches!(
        b.pick(A, n, "o1"),
        Err(HostError::InvalidInput(_))
    ));
    let list = offers(&mut b);
    assert!(b.pick(A, n + 1, &list[0].0).is_err());
    assert!(b.pick(A, n, "o999").is_err());
    assert!(b.pick(Z, n, &list[0].0).is_err());
    let p = b.pick(A, n, &list[0].0).unwrap();
    assert_eq!(
        (p.supplier.as_str(), p.epoch, p.job.as_str()),
        (W, 1, "fetch")
    );
    assert_eq!(p.args, vec![("m".into(), Value::Text("one".into()))]);
    b.started(A, &p, 7);
    assert_eq!(b.pick(A, n, &list[0].0), Err(HostError::Busy));
    // After it ends, again.
    b.ended(W, 7, Err("no"));
    assert!(b.pick(A, n, &list[0].0).is_ok());
}

#[test]
fn progress_keeps_the_latest_and_one_end_follows() {
    let (mut b, _) = running();
    b.progress(W, 7, Some(0.1), "a");
    b.progress(W, 7, Some(7.0), " b\nc ");
    // Another job of the supplier is not the asker's business.
    b.progress(W, 8, Some(0.9), "other");
    b.ended(W, 8, Ok(()));
    b.ended(W, 7, Ok(()));
    b.ended(W, 7, Ok(()));
    b.progress(W, 7, None, "late");
    assert_eq!(
        events(&mut b, A),
        vec![
            SupplyEvent::Progress {
                fraction: Some(1.0),
                text: "b c".into()
            },
            SupplyEvent::Done
        ]
    );
}

#[test]
fn an_error_is_failed_with_its_text_and_a_cancel_is_stopped() {
    for (error, shown) in [("No wind\nthere", "No wind there"), ("  ", "Failed")] {
        let (mut b, _) = running();
        b.ended(W, 7, Err(error));
        assert_eq!(events(&mut b, A), vec![SupplyEvent::Failed(shown.into())]);
    }
    for result in [Ok(()), Err("cancelled")] {
        let (mut b, _) = running();
        b.cancelled(W, 7);
        b.progress(W, 7, None, "still");
        b.ended(W, 7, result);
        assert_eq!(events(&mut b, A), vec![SupplyEvent::Stopped]);
    }
}

#[test]
fn cancel_names_only_this_asks_job() {
    let (mut b, n) = running();
    assert_eq!(b.cancel(A, n), Ok(Some((W.into(), 7))));
    assert!(b.cancel(A, n + 1).is_err());
    assert!(b.cancel(Z, n).is_err());
    let (mut b, n, _) = offered();
    assert_eq!(
        b.cancel(A, n),
        Ok(None),
        "no job: nothing of the supplier's"
    );
}

#[test]
fn cancel_drops_an_ask_that_waits() {
    let mut b = Broker::default();
    let n = ask(&mut b, &[W], 0);
    assert_eq!(b.cancel(A, n), Ok(None));
    assert_eq!(events(&mut b, W), vec![]);
    assert_eq!(b.next_due(), None);
    assert_eq!(answer(&mut b, W, "Supplier", n, &["late"]), Ok(()));
    assert_eq!(events(&mut b, A), vec![]);
}

#[test]
fn a_supplier_that_stops_has_answered_with_none() {
    let mut b = Broker::default();
    let n = ask(&mut b, &[W, Z], 0);
    answer(&mut b, Z, "Zed", n, &["z"]).unwrap();
    // W was reloaded.
    b.sync(|id| match id {
        W => Some(Alive {
            epoch: 2,
            job: None,
        }),
        _ => alive(None),
    });
    assert_eq!(events(&mut b, W), vec![]);
    assert_eq!(offers(&mut b).len(), 1);
}

#[test]
fn a_supplier_that_stops_mid_job_is_failed() {
    let stopped = vec![SupplyEvent::Failed("Stopped".into())];
    let cases: [fn(&str) -> Option<Alive>; 3] = [
        // Not running.
        |id| if id == W { None } else { alive(None) },
        // Running again.
        |id| {
            Some(Alive {
                epoch: if id == W { 2 } else { 1 },
                job: None,
            })
        },
        // The job is gone.
        |_| alive(None),
    ];
    for case in cases {
        let (mut b, _) = running();
        b.sync(|_| alive(Some(7)));
        assert_eq!(events(&mut b, A), vec![]);
        b.sync(case);
        assert_eq!(events(&mut b, A), stopped);
        b.sync(case);
        assert_eq!(events(&mut b, A), vec![]);
    }
    // One that was cancelled first is stopped, not failed.
    let (mut b, _) = running();
    b.cancelled(W, 7);
    b.sync(|_| alive(None));
    assert_eq!(events(&mut b, A), vec![SupplyEvent::Stopped]);
}

#[test]
fn an_asker_that_stops_is_forgotten() {
    let (mut b, n) = running();
    b.progress(W, 7, None, "on");
    b.sync(|id| if id == A { None } else { alive(Some(7)) });
    assert_eq!(events(&mut b, A), vec![]);
    assert!(b.cancel(A, n).is_err(), "nothing of it is left");
    b.ended(W, 7, Ok(()));
    assert_eq!(events(&mut b, A), vec![]);
    // One that waits takes its asked back.
    let mut b = Broker::default();
    ask(&mut b, &[W], 0);
    b.sync(|id| if id == A { None } else { alive(None) });
    assert_eq!(events(&mut b, W), vec![]);
    assert_eq!(b.next_due(), None);
}

#[test]
fn an_event_that_could_not_be_sent_goes_first_again() {
    let mut b = Broker::default();
    let n = ask(&mut b, &[], 0);
    let e = b.next_event(A).unwrap();
    b.put_back(A, e.clone());
    assert!(b.pick(A, n, "o1").is_err(), "not delivered");
    assert_eq!(events(&mut b, A), vec![e]);
}

/// The offers event the asker was sent first, with `ask`'s one supplier.
fn first_offers(b: &mut Broker) -> (u64, SupplyEvent) {
    let n = ask(b, &[W, Z], 0);
    events(b, W);
    answer(b, W, "Supplier", n, &["one", "two"]).unwrap();
    b.due(ms(2000));
    (n, b.next_event(A).unwrap())
}

#[test]
fn delivered_offers_come_again_the_same() {
    let mut b = Broker::default();
    let (_, first) = first_offers(&mut b);
    b.offers_again();
    assert_eq!(events(&mut b, A), vec![first.clone()]);
    // And each time after.
    b.offers_again();
    assert_eq!(events(&mut b, A), vec![first]);
}

#[test]
fn offers_that_were_not_delivered_do_not_come_twice() {
    let mut b = Broker::default();
    // Still collecting.
    let n = ask(&mut b, &[W], 0);
    b.offers_again();
    assert_eq!(events(&mut b, A), vec![]);
    // Made and waiting.
    answer(&mut b, W, "Supplier", n, &["one"]).unwrap();
    b.offers_again();
    assert_eq!(events(&mut b, A).len(), 1);
    // Put back before they ever reached it.
    ask(&mut b, &[], 5000);
    let e = b.next_event(A).unwrap();
    b.put_back(A, e);
    b.offers_again();
    assert_eq!(events(&mut b, A).len(), 1);
    // A held ask.
    ask(&mut b, &[W], 5001);
    b.offers_again();
    assert_eq!(events(&mut b, A), vec![]);
}

#[test]
fn only_one_repeat_waits() {
    let mut b = Broker::default();
    let (_, first) = first_offers(&mut b);
    b.offers_again();
    b.offers_again();
    assert_eq!(events(&mut b, A), vec![first]);
}

#[test]
fn a_repeat_put_back_leaves_the_offers_to_pick() {
    let mut b = Broker::default();
    let (n, first) = first_offers(&mut b);
    let SupplyEvent::Offers { offers, .. } = &first else {
        panic!("not offers")
    };
    b.offers_again();
    assert!(b.pick(A, n, &offers[0].id).is_ok(), "while it waits");
    let e = b.next_event(A).unwrap();
    b.put_back(A, e);
    assert!(b.pick(A, n, &offers[0].id).is_ok(), "after it came back");
    b.offers_again();
    assert_eq!(events(&mut b, A), vec![first]);
}

#[test]
fn a_repeat_during_a_job_pushes_out_no_end() {
    let (mut b, n, list) = offered();
    // As many ends wait as may, and progress of one more job.
    for job in 0..ASKER_QUEUE_MAX as u64 {
        let p = b.pick(A, n, &list[0].0).unwrap();
        b.started(A, &p, job);
        b.ended(W, job, Err(&job.to_string()));
    }
    b.offers_again();
    let got = events(&mut b, A);
    assert!(matches!(got[0], SupplyEvent::Offers { .. }), "{got:?}");
    let ends: Vec<SupplyEvent> = (0..ASKER_QUEUE_MAX)
        .map(|j| SupplyEvent::Failed(j.to_string()))
        .collect();
    assert_eq!(got[1..], ends[..]);
    // A waiting repeat makes no room smaller either.
    b.offers_again();
    for job in 0..ASKER_QUEUE_MAX as u64 {
        let p = b.pick(A, n, &list[0].0).unwrap();
        b.started(A, &p, job);
        b.ended(W, job, Err(&job.to_string()));
    }
    assert_eq!(events(&mut b, A)[1..], ends[..]);
}

#[test]
fn a_repeat_goes_with_its_ask() {
    let mut b = Broker::default();
    first_offers(&mut b);
    b.offers_again();
    b.drop_asker(A);
    assert_eq!(events(&mut b, A), vec![]);
}

#[test]
fn the_events_that_wait_are_bounded() {
    let (mut b, n, list) = offered();
    for job in 0..100 {
        let p = b.pick(A, n, &list[0].0).unwrap();
        b.started(A, &p, job);
        b.progress(W, job, None, "on");
        b.ended(W, job, Ok(()));
    }
    assert!(events(&mut b, A).len() <= 8);
}

#[test]
fn the_offers_say_how_many_did_not_answer() {
    // Nobody to ask.
    let mut b = Broker::default();
    ask(&mut b, &[], 0);
    assert_eq!(unanswered(&mut b), (0, 0));
    // All answered.
    let n = ask(&mut b, &[W], 1000);
    answer(&mut b, W, "Supplier", n, &[]).unwrap();
    assert_eq!(unanswered(&mut b), (0, 0));
    // One of two is slow, and one of those that answered badly counts too.
    let n = ask(&mut b, &[W, Z], 2000);
    answer(&mut b, W, "Supplier", n, &["w"]).unwrap();
    b.due(ms(4000));
    assert_eq!(unanswered(&mut b), (1, 1));
    let n = ask(&mut b, &[W, Z], 5000);
    assert!(answer(&mut b, W, "Supplier", n, &[" "]).is_err());
    b.due(ms(7000));
    assert_eq!(unanswered(&mut b), (0, 2));
    // One that stopped has answered, with none.
    ask(&mut b, &[W, Z], 8000);
    b.sync(|id| if id == W { None } else { alive(None) });
    b.due(ms(10_000));
    assert_eq!(unanswered(&mut b), (0, 1));
}

#[test]
fn a_supplier_that_may_no_longer_supply_has_answered_with_none() {
    // Before it was told: the asked goes too.
    let mut b = Broker::default();
    ask(&mut b, &[W, Z], 0);
    assert_eq!(b.waiting(), [W, Z]);
    b.withdraw(W);
    assert_eq!(events(&mut b, W), vec![]);
    b.due(ms(2000));
    assert_eq!(unanswered(&mut b), (0, 1));
    assert!(b.waiting().is_empty(), "the offers went");
    // After it answered, while another is waited for: its offers go.
    let n = ask(&mut b, &[W, Z], 3000);
    answer(&mut b, W, "Supplier", n, &["w"]).unwrap();
    b.withdraw(W);
    answer(&mut b, Z, "Zed", n, &["z"]).unwrap();
    assert_eq!(unanswered(&mut b), (1, 0));
    // The last one waited for: the offers go at once.
    ask(&mut b, &[W], 6000);
    b.withdraw(W);
    assert_eq!(unanswered(&mut b), (0, 0));
}

fn asked(ask: u64) -> SupplyEvent {
    SupplyEvent::Asked { ask, want: want() }
}

#[test]
fn an_ask_within_a_second_of_one_sent_is_held_and_sent_later() {
    let (mut b, n, list) = offered();
    let held = b.ask(A, 1, &want(), ms(500)).unwrap();
    assert_ne!(held, n);
    // It takes the old one's place at once.
    assert!(b.pick(A, n, &list[0].0).is_err());
    assert_eq!(b.next_due(), Some(ms(1000)));
    assert!(b.due_to_send(ms(999)).is_empty());
    send(&mut b, &[W], 999);
    assert_eq!(events(&mut b, W), vec![]);
    assert!(b.waiting().is_empty(), "nobody is asked yet");
    b.due(ms(900_000));
    assert_eq!(events(&mut b, A), vec![], "no offers before it is sent");
    // Those there are then: one stopped, another started.
    assert_eq!(b.due_to_send(ms(1000)), [A]);
    send(&mut b, &[Z], 1000);
    assert_eq!(events(&mut b, W), vec![]);
    assert_eq!(events(&mut b, Z), vec![asked(held)]);
    assert_eq!(b.next_due(), Some(ms(3000)), "two seconds from the sending");
    // The second counts from the sending.
    ask(&mut b, &[Z], 1999);
    assert_eq!(b.next_due(), Some(ms(2000)));
}

#[test]
fn fifty_asks_in_a_second_send_the_first_and_the_last() {
    let mut b = Broker::default();
    let mut ids = Vec::new();
    let mut sent = Vec::new();
    for i in 0..50 {
        ids.push(ask(&mut b, &[W], i * 10));
        sent.extend(events(&mut b, W));
    }
    send(&mut b, &[W], 1000);
    sent.extend(events(&mut b, W));
    assert_eq!(sent, [asked(ids[0]), asked(ids[49])]);
}

#[test]
fn with_nobody_to_ask_the_empty_offers_come_when_it_is_sent() {
    let mut b = Broker::default();
    ask(&mut b, &[], 0);
    assert_eq!(unanswered(&mut b), (0, 0), "at once");
    ask(&mut b, &[], 10);
    assert_eq!(events(&mut b, A), vec![]);
    send(&mut b, &[], 1000);
    assert_eq!(unanswered(&mut b), (0, 0));
}

#[test]
fn a_held_ask_is_dropped_cleanly() {
    let drops: [fn(&mut Broker, u64); 3] = [
        |b, n| assert_eq!(b.cancel(A, n), Ok(None)),
        |b, _| b.drop_asker(A),
        |b, _| b.sync(|id| if id == A { None } else { alive(None) }),
    ];
    for drop in drops {
        let mut b = Broker::default();
        ask(&mut b, &[W], 0);
        events(&mut b, W);
        let n = ask(&mut b, &[W], 10);
        drop(&mut b, n);
        assert_eq!(b.next_due(), None);
        assert!(b.due_to_send(ms(5000)).is_empty());
        send(&mut b, &[W], 5000);
        assert_eq!(events(&mut b, W), vec![]);
        assert_eq!(events(&mut b, A), vec![]);
    }
}
