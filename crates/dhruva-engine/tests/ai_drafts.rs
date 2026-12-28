// SPDX-License-Identifier: GPL-3.0-or-later
//! Drafts proposed by AI apps: nothing happens until a person approves, the
//! engine checks every route itself, and a draft to follow a route never
//! replaces a followed one and never starts during a MOB.

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;
mod common;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::timing::{HANG_GUARD, core_takes};
use common::{FakeClock, drain, fix_at};
use dhruva_core::LatLon;
use dhruva_engine::drafts::MAX_PER_SOURCE;
use dhruva_engine::plugins::PluginEvent;
use dhruva_engine::{
    AiDraft, AiDraftData, AiDraftRefused, DraftCheck, DraftEnd, DraftKind, DraftSource,
    DraftSummary, Engine, EngineError, EngineEvent, FOLLOW_LIFETIME_MS, OpenHooks, Route, Waypoint,
};
use dhruva_plugin_protocol::{LatLon as WireLatLon, MarkData, ProposedData, RouteData, TrackData};
use s57_writer::{CellSpec, write_cell};
use tempfile::TempDir;
use uuid::Uuid;

const FOLLOW_WAY: &str = "The way from the boat to the first point is not checked.";
const TIDE: &str = "Chart depths. The tide is not added.";
/// In the test cell: its water, then across its land.
const WATER: [(f64, f64); 2] = [(40.02, -73.96), (40.02, -73.93)];
const LAND: [(f64, f64); 2] = [(40.05, -73.97), (40.05, -73.93)];

struct Rig {
    dir: TempDir,
    clock: FakeClock,
    e: Engine,
    app: Uuid,
}

impl Rig {
    /// The test cell, its water 6 to 20 m deep, and a safety depth of 5 m.
    fn new() -> Rig {
        let dir = TempDir::new().unwrap();
        let charts = cell_folder(&dir, "charts", 6.0);
        let clock = FakeClock::new();
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugins_disabled = true;
        cfg.chart_dirs = vec![charts];
        let e = common::open(cfg);
        assert!(e.wait_for_data_open(Duration::from_secs(20)));
        let r = Rig {
            dir,
            clock,
            e,
            app: Uuid::new_v4(),
        };
        r.safety_depth(5.0);
        r
    }

    fn safety_depth(&self, m: f64) {
        let mut s = self.e.s52_settings();
        (s.shallow_m, s.safety_m, s.deep_m) = (2.0, m, 30.0);
        self.e.set_s52_settings(s).unwrap();
    }

    fn draft(&self, what: AiDraftData) -> AiDraft {
        AiDraft {
            id: Uuid::new_v4(),
            app: self.app,
            app_name: "Test app".into(),
            made: self.clock.now(),
            what,
            note: None,
        }
    }

    fn add(&self, what: AiDraftData) -> DraftSummary {
        self.e.add_ai_draft(&self.draft(what)).unwrap()
    }

    fn propose_follow(&self, route: Uuid) -> Result<DraftSummary, AiDraftRefused> {
        self.e
            .add_ai_draft(&self.draft(AiDraftData::StartRoute(route)))
    }

    /// The draft as it is after everything has been checked.
    fn checked(&self, id: Uuid) -> DraftSummary {
        while self.e.check_ai_draft() {}
        self.now(id)
    }

    fn now(&self, id: Uuid) -> DraftSummary {
        let all = self.e.draft_summaries();
        all.into_iter().find(|d| d.id == id).expect("still waiting")
    }

    fn save(&self, name: &str, points: &[(f64, f64)]) -> Route {
        let r = route(name, points);
        self.e.save_route(&r).unwrap();
        r
    }

    /// How drafts ended since the last look.
    fn ends(&self) -> Vec<(Uuid, DraftEnd)> {
        let ends = self.e.take_ai_ends();
        ends.into_iter().map(|x| (x.draft, x.end)).collect()
    }

    fn approve(&self, d: &DraftSummary) -> Result<(), EngineError> {
        self.e.approve_draft(d.id, d.hash)
    }

    fn stored_follow(&self) -> Option<serde_json::Value> {
        let db = self.dir.path().join("data").join("dhruva-safety.sqlite");
        rusqlite::Connection::open(db)
            .unwrap()
            .query_row("SELECT value FROM state WHERE key = 'follow'", [], |r| {
                r.get::<_, String>(0)
            })
            .ok()
            .map(|j| serde_json::from_str(&j).unwrap())
    }
}

fn cell_folder(dir: &TempDir, name: &str, depth_m: f64) -> PathBuf {
    let charts = dir.path().join(name);
    std::fs::create_dir(&charts).unwrap();
    write_cell(
        &charts.join("DH5TEST1.000"),
        CellSpec {
            depare_m: (depth_m, 20.0),
            ..CellSpec::default()
        },
    );
    charts
}

fn route(name: &str, points: &[(f64, f64)]) -> Route {
    Route {
        id: Uuid::new_v4(),
        name: name.into(),
        points: points
            .iter()
            .enumerate()
            .map(|(i, (lat, lon))| Waypoint {
                id: Uuid::new_v4(),
                name: format!("P{i}"),
                pos: LatLon {
                    lat: *lat,
                    lon: *lon,
                },
                sym: None,
                note: None,
                created: None,
                eta: None,
            })
            .collect(),
    }
}

fn at(p: &(f64, f64)) -> WireLatLon {
    WireLatLon {
        lat_deg: p.0,
        lon_deg: p.1,
    }
}

fn new_route(name: &str, points: &[(f64, f64)]) -> AiDraftData {
    AiDraftData::New(ProposedData::NewRoute(RouteData {
        name: name.into(),
        points: points.iter().map(at).collect(),
    }))
}

fn new_marks(names: &[&str]) -> AiDraftData {
    let mark = |n: &&str| MarkData {
        id: String::new(),
        name: n.to_string(),
        at: at(&WATER[0]),
    };
    AiDraftData::New(ProposedData::NewMarks(names.iter().map(mark).collect()))
}

#[track_caller]
fn assert_invalid(r: Result<(), EngineError>, text: &str) {
    match r {
        Err(EngineError::InvalidInput(t)) if t == text => {}
        other => panic!("wanted {text:?}, got {other:?}"),
    }
}

const DRAFTS_CHANGED: EngineEvent = EngineEvent::Plugins(PluginEvent::DraftsChanged);

#[test]
fn ai_route_waits_and_saves_only_on_approval() {
    let r = Rig::new();
    let rx = r.e.subscribe();
    let mut d = r.draft(new_route("Out", &WATER));
    d.note = Some("Stays in \u{202e}deep water".into());
    d.app_name = "My \"app\"\n".into();
    let s = r.e.add_ai_draft(&d).unwrap();
    assert_eq!((s.id, s.kind), (d.id, DraftKind::Route));
    assert_eq!(s.source, DraftSource::Ai(r.app));
    assert_eq!(s.source_name, "My 'app'");
    assert_eq!(s.note.as_deref(), Some("Stays in  deep water"));
    assert!(s.summary.starts_with("New route \"Out\", 1 leg, "));
    assert_eq!(s.created_ms, r.clock.now().timestamp_millis());
    assert!(drain(&rx).contains(&DRAFTS_CHANGED));
    assert!(r.e.list_routes().unwrap().is_empty(), "nothing is saved");

    // The same id again is refused, while it waits and just after it ended.
    let again = || r.e.add_ai_draft(&d);
    assert!(matches!(again(), Err(AiDraftRefused::Bad(_))));
    r.approve(&s).unwrap();
    assert!(matches!(again(), Err(AiDraftRefused::Bad(_))));
    let saved = r.e.list_routes().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "Out");
    assert_eq!(r.e.active_route_id(), None, "saved, not followed");

    let ends = r.e.take_ai_ends();
    assert_eq!(ends.len(), 1);
    assert_eq!((ends[0].draft, ends[0].app), (s.id, r.app));
    assert_eq!(ends[0].end, DraftEnd::Approved);
    assert_eq!(ends[0].saved, [saved[0].id]);
    assert!(r.e.take_ai_ends().is_empty(), "each is told once");

    // Marks: no check. Dismissed, none is saved.
    let m = r.add(new_marks(&["a", "b"]));
    assert_eq!(
        (m.check.clone(), m.warning(), m.check_note()),
        Default::default()
    );
    r.e.dismiss_draft(m.id).unwrap();
    assert_eq!(r.ends(), [(m.id, DraftEnd::Dismissed)]);
    assert!(r.e.list_waypoints().unwrap().is_empty());
    // Approved, both are.
    let m = r.add(new_marks(&["a", "b"]));
    r.approve(&m).unwrap();
    assert_eq!(r.e.take_ai_ends()[0].saved.len(), 2);
    assert_eq!(r.e.list_waypoints().unwrap().len(), 2);

    // A track is not an AI's to propose.
    let track = AiDraftData::New(ProposedData::NewTrack(TrackData {
        name: "T".into(),
        points: WATER.iter().map(|p| (0, at(p))).collect(),
    }));
    let track = r.e.add_ai_draft(&r.draft(track));
    assert!(matches!(track, Err(AiDraftRefused::Bad(_))), "{track:?}");
}

#[test]
fn route_over_land_warns_and_can_still_be_approved() {
    let r = Rig::new();
    let points = [WATER[0], WATER[1], LAND[1], LAND[0]];
    let s = r.checked(r.add(new_route("Over", &points)).id);
    assert_eq!(s.warning().as_deref(), Some("Leg 3 crosses land."));
    let note = s.check_note().unwrap();
    assert!(note.starts_with("Leg 3 crosses land."), "{note}");
    assert!(note.ends_with(TIDE), "{note}");
    r.approve(&s).unwrap();
    assert_eq!(r.e.list_routes().unwrap().len(), 1);
}

#[test]
fn unchecked_route_says_not_checked_yet_then_changes_hash() {
    let r = Rig::new();
    let first = r.add(new_route("Out", &WATER));
    assert_eq!(first.check, Some(DraftCheck::NotYet));
    assert_eq!(first.warning().as_deref(), Some("Not checked yet."));
    assert!(r.e.check_ai_draft(), "one needed it");
    assert!(!r.e.check_ai_draft(), "none is left");
    let s = r.now(first.id);
    assert_eq!(s.warning(), None, "{:?}", s.check);
    assert_eq!(
        s.check_note().unwrap(),
        format!(
            "All legs are clear of land, dangers and water shallower than 5.0 m on the charts \
             read. {TIDE}"
        )
    );
    assert_ne!(s.hash, first.hash);
    assert_invalid(r.approve(&first), "draft changed");
    assert!(r.e.list_routes().unwrap().is_empty());
    r.approve(&s).unwrap();
}

#[test]
fn before_the_first_chart_scan_nothing_is_checked() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let (go, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugins_disabled = true;
    let e = Engine::open_with_hooks(
        cfg,
        OpenHooks {
            before_chart_scan: Some(Arc::new(move || {
                let _ = wait.lock().unwrap().recv_timeout(HANG_GUARD);
            })),
            ..Default::default()
        },
    )
    .unwrap();
    let d = AiDraft {
        id: Uuid::new_v4(),
        app: Uuid::new_v4(),
        app_name: "Test app".into(),
        made: clock.now(),
        what: new_route("Out", &WATER),
        note: None,
    };
    e.add_ai_draft(&d).unwrap();
    assert!(!e.check_ai_draft());
    assert_eq!(e.draft_summaries()[0].check, Some(DraftCheck::NotYet));
    go.send(()).unwrap();
    assert!(e.wait_for_first_chart_scan(HANG_GUARD));
    assert!(e.check_ai_draft());
    assert_ne!(e.draft_summaries()[0].check, Some(DraftCheck::NotYet));
}

#[test]
fn deeper_safety_depth_or_new_charts_checks_again() {
    let r = Rig::new();
    r.safety_depth(2.0);
    let clear = r.checked(r.add(new_route("Out", &WATER)).id);
    assert_eq!(clear.warning(), None);

    r.safety_depth(10.0);
    // Refused at once, before the check has run again.
    assert_invalid(r.approve(&clear), "draft changed");
    assert_eq!(
        r.now(clear.id).warning().as_deref(),
        Some("Not checked yet.")
    );
    let shallow = r.checked(clear.id);
    let warning = "Leg 1 has a danger or water shallower than 10.0 m.";
    assert_eq!(shallow.warning().as_deref(), Some(warning));
    assert_invalid(r.approve(&clear), "draft changed");
    assert!(!r.e.check_ai_draft(), "nothing has changed since");

    // Back to 2 m, and then other charts: 1 m deep there.
    r.safety_depth(2.0);
    let clear = r.checked(clear.id);
    assert_eq!(clear.warning(), None);
    let other = cell_folder(&r.dir, "other", 1.0);
    assert!(r.e.set_chart_dirs(vec![other]).is_empty());
    assert_invalid(r.approve(&clear), "draft changed");
    let shallow = r.checked(clear.id);
    let warning = "Leg 1 has a danger or water shallower than 2.0 m.";
    assert_eq!(shallow.warning().as_deref(), Some(warning));
    assert!(r.e.list_routes().unwrap().is_empty());
}

#[test]
fn missing_chart_folder_never_says_clear() {
    let r = Rig::new();
    let charts = r.dir.path().join("charts");
    let empty = r.dir.path().join("card");
    std::fs::create_dir(&empty).unwrap();
    let id = r.add(new_route("Out", &WATER)).id;
    let missing = |name| format!("A chart folder is missing: \"{name}\". No leg is called clear.");
    // Never read, so it may hold charts of anywhere.
    let leg = "Leg 1 can't be checked.";
    for (gone, name) in [(r.dir.path().join("gone"), "gone"), (empty, "card")] {
        r.e.set_chart_dirs(vec![charts.clone(), gone]);
        let s = r.checked(id);
        let said = missing(name);
        assert_eq!(s.warning().as_deref(), Some(said.as_str()));
        assert_eq!(s.check_note().unwrap(), format!("{said} {leg} {TIDE}"));
    }
    // A finding about a leg comes first.
    let s = r.checked(r.add(new_route("Over", &LAND)).id);
    assert_eq!(s.warning().as_deref(), Some("Leg 1 crosses land."));
    assert!(s.check_note().unwrap().contains(&missing("card")));
    // A chart that cannot be read is a finding too.
    // Starts as a chart does, and is cut short.
    std::fs::write(charts.join("BAD00001.000"), b"00120 ").unwrap();
    let errors = r.e.set_chart_dirs(vec![charts]);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let s = r.checked(id);
    // It never opened, so it may lie anywhere: the leg is not clear either.
    let said = "Some charts could not be read. No leg is called clear.";
    assert_eq!(s.warning().as_deref(), Some(said));
    let note = s.check_note().unwrap();
    assert!(note.contains(&format!("{said} {leg}")), "{note}");
    assert!(!note.contains("All legs are clear"), "{note}");
}

#[test]
fn a_card_of_pictures_only_is_not_named_as_missing() {
    let r = Rig::new();
    let charts = r.dir.path().join("charts");
    let card = r.dir.path().join("card");
    std::fs::create_dir(&card).unwrap();
    let corners = [
        (0.0, 0.0, 41.0, -75.0),
        (4.0, 0.0, 41.0, -73.0),
        (4.0, 4.0, 39.0, -73.0),
        (0.0, 4.0, 39.0, -75.0),
    ];
    let colours = [[0, 0, 0], [200, 20, 20]];
    let kap = card.join("a.kap");
    bsb_writer::write_bsb(&kap, 4, 4, 1, &colours, &[1u8; 16], &corners, 200_000);
    assert!(r.e.set_chart_dirs(vec![charts, card.clone()]).is_empty());
    let id = r.add(new_route("Out", &WATER)).id;
    std::fs::remove_dir_all(&card).unwrap();
    let s = r.checked(id);
    assert_eq!(s.warning(), None);
    assert!(!s.check_note().unwrap().contains("missing"));
}

#[test]
fn follow_draft_says_the_way_to_the_first_point() {
    let r = Rig::new();
    let bay = r.save("Harbour Bay", &WATER);
    let s = r.propose_follow(bay.id).unwrap();
    assert_eq!((s.kind, s.point_count), (DraftKind::StartRoute, 2));
    let start = "Start following \"Harbour Bay\", 1 leg, ";
    assert!(s.summary.starts_with(start), "{}", s.summary);
    assert!(s.summary.ends_with(" nm"), "{}", s.summary);
    assert_eq!(s.warning().as_deref(), Some("Not checked yet."));
    assert_eq!(s.check_note().as_deref(), Some(FOLLOW_WAY));
    let s = r.checked(s.id);
    assert_eq!(s.warning().as_deref(), Some(FOLLOW_WAY));
    let note = s.check_note().unwrap();
    assert!(note.starts_with("All legs are clear of land"), "{note}");
    assert!(note.ends_with(&format!("{FOLLOW_WAY} {TIDE}")), "{note}");

    // A "Go to" route has no leg at all, so none is called clear.
    let go_to = r.save("Go to", &WATER[..1]);
    let s = r.checked(r.propose_follow(go_to.id).unwrap().id);
    assert_eq!(s.summary, "Start following \"Go to\", 1 point");
    assert_eq!(s.warning().as_deref(), Some(FOLLOW_WAY));
    assert_eq!(s.check_note().as_deref(), Some(FOLLOW_WAY));

    // Land is the first thing to say, and the way is still said.
    let over = r.save("Over", &LAND);
    let s = r.checked(r.propose_follow(over.id).unwrap().id);
    assert_eq!(s.warning().as_deref(), Some("Leg 1 crosses land."));
    assert!(s.check_note().unwrap().contains(FOLLOW_WAY));
}

#[test]
fn follow_refused_while_following_or_mob_or_unknown_route() {
    let r = Rig::new();
    let bay = r.save("Harbour Bay", &WATER);
    let nowhere = r.propose_follow(Uuid::new_v4());
    assert_eq!(nowhere, Err(AiDraftRefused::NoSuchRoute));
    r.e.activate_route(bay.id).unwrap();
    let following = r.propose_follow(bay.id);
    assert_eq!(following, Err(AiDraftRefused::Following));
    r.e.mark_mob();
    assert_eq!(r.propose_follow(bay.id), Err(AiDraftRefused::Mob));
    assert!(r.e.drafts().is_empty());
    assert!(r.ends().is_empty(), "a refused draft was never one");
    // A new route may be proposed all the same: it only waits.
    r.add(new_route("Out", &WATER));
}

#[test]
fn follow_refused_while_the_safety_file_is_locked() {
    let r = Rig::new();
    let bay = r.save("Harbour Bay", &WATER);
    let Rig { dir, clock, e, app } = r;
    drop(e);
    let db = dir.path().join("data").join("dhruva-safety.sqlite");
    let lock = rusqlite::Connection::open(db).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    let e = Engine::open(common::config(dir.path(), &clock)).unwrap();
    assert!(!e.nav_snapshot().safety_open);
    let r = Rig { dir, clock, e, app };
    // A followed route or a MOB may be in that file.
    assert_eq!(r.propose_follow(bay.id), Err(AiDraftRefused::NotReady));
    lock.execute_batch("ROLLBACK").unwrap();
    r.e.set_safety_retry(Duration::from_millis(100));
    assert!(r.e.wait_for_safety_open(Duration::from_secs(60)));
    assert!(r.e.wait_for_data_open(Duration::from_secs(60)));
    r.propose_follow(bay.id).unwrap();
}

#[test]
fn follow_dropped_on_edit_delete_activate_and_resume() {
    let r = Rig::new();
    let mut bay = r.save("Harbour Bay", &WATER);
    let other = r.save("Other", &WATER);

    let edited = r.propose_follow(bay.id).unwrap();
    let kept = r.propose_follow(other.id).unwrap();
    let new = r.add(new_route("Out", &WATER));
    bay.points[1].pos.lat += 0.001;
    r.e.save_route(&bay).unwrap();
    assert_eq!(r.ends(), [(edited.id, DraftEnd::RouteChanged)]);
    assert!(matches!(r.approve(&edited), Err(EngineError::NotFound)));

    r.e.delete_route(other.id).unwrap();
    assert_eq!(r.ends(), [(kept.id, DraftEnd::RouteChanged)]);

    // Any route that starts drops them all.
    let third = r.save("Third", &WATER);
    let d = r.propose_follow(bay.id).unwrap();
    r.e.activate_route(third.id).unwrap();
    assert_eq!(r.ends(), [(d.id, DraftEnd::RouteStarted)]);

    // A MOB suspends the route; proposed after it, dropped by the resume.
    r.e.mark_mob();
    r.e.clear_mob().unwrap();
    let d = r.propose_follow(bay.id).unwrap();
    r.e.resume_suspended_route().unwrap();
    assert_eq!(r.ends(), [(d.id, DraftEnd::RouteStarted)]);

    // The new route is none of that.
    let left: Vec<_> = r.e.draft_summaries().iter().map(|d| d.id).collect();
    assert_eq!(left, [new.id]);
}

#[test]
fn follow_approval_refused_if_the_route_changed_as_it_was_approved() {
    let r = Arc::new(Rig::new());
    for delete in [false, true] {
        let bay = r.save("Harbour Bay", &WATER);
        let d = r.propose_follow(bay.id).unwrap();
        let in_hook = r.clone();
        r.e.set_approve_pause(Some(Arc::new(move || {
            if delete {
                in_hook.e.delete_route(bay.id).unwrap();
            } else {
                let mut b = bay.clone();
                b.points[0].pos.lat += 0.001;
                in_hook.e.save_route(&b).unwrap();
            }
        })));
        assert!(matches!(r.approve(&d), Err(EngineError::InvalidInput(_))));
        r.e.set_approve_pause(None);
        assert_eq!(r.e.active_route_id(), None);
        assert_eq!(r.ends(), [(d.id, DraftEnd::RouteChanged)]);
        assert!(r.e.drafts().is_empty());
    }
}

#[test]
fn follow_approval_refused_during_mob_and_the_draft_stays() {
    let r = Rig::new();
    let bay = r.save("Harbour Bay", &WATER);
    let d = r.checked(r.propose_follow(bay.id).unwrap().id);
    r.e.mark_mob();
    assert_invalid(r.approve(&d), "Clear the MOB first");
    assert_eq!(r.e.active_route_id(), None);
    assert_eq!(r.stored_follow(), None);
    assert_eq!(r.now(d.id), d, "it waits as it was");
    assert!(r.ends().is_empty());
    r.e.clear_mob().unwrap();
    r.approve(&d).unwrap();
    assert_eq!(r.e.active_route_id(), Some(bay.id));
}

#[test]
fn follow_approval_never_replaces_a_followed_route() {
    let r = Arc::new(Rig::new());
    let bay = r.save("Harbour Bay", &WATER);
    let first = r.save("First", &WATER);
    let d = r.propose_follow(bay.id).unwrap();
    // The person starts another route just as the draft is being approved.
    let in_hook = r.clone();
    r.e.set_approve_pause(Some(Arc::new(move || {
        in_hook.e.activate_route(first.id).unwrap();
    })));
    let refused = r.approve(&d);
    r.e.set_approve_pause(None);
    assert_invalid(refused, "A route is being followed. Stop it first");
    assert_eq!(r.e.active_route().unwrap().name, "First");
    assert_eq!(r.stored_follow().unwrap()["route"]["name"], "First");
    assert!(r.e.drafts().is_empty(), "it goes, as any route that starts");
    assert_eq!(r.ends(), [(d.id, DraftEnd::RouteStarted)]);
}

#[test]
fn follow_approval_equals_a_tap() {
    let r = Rig::new();
    let bay = r.save("Harbour Bay", &WATER);
    let fix = LatLon {
        lat: 40.01,
        lon: -73.96,
    };
    let start = |go: &dyn Fn()| {
        r.e.push_fix(fix_at(fix, &r.clock));
        let rx = r.e.subscribe();
        go();
        let mut events = drain(&rx);
        events.retain(|e| *e != DRAFTS_CHANGED);
        r.e.push_fix(fix_at(fix, &r.clock));
        let seen = (
            events,
            r.e.active_route(),
            r.stored_follow(),
            r.e.follow_status(),
        );
        r.e.deactivate_route();
        seen
    };
    let tap = start(&|| r.e.activate_route(bay.id).unwrap());
    let d = r.propose_follow(bay.id).unwrap();
    let approved = start(&|| r.approve(&d).unwrap());
    assert!(!tap.0.is_empty() && tap.2.is_some() && tap.3.is_some());
    assert_eq!(tap.1.as_ref(), Some(&bay));
    assert_eq!(approved, tap);
    let ends = r.e.take_ai_ends();
    assert_eq!((ends[0].end, ends[0].saved.len()), (DraftEnd::Approved, 0));
}

#[test]
fn follow_expires_after_15_minutes_and_a_clock_set_back_does_not_extend() {
    let r = Rig::new();
    let bay = r.save("Harbour Bay", &WATER);
    let d = r.propose_follow(bay.id).unwrap();
    let long = r.add(new_route("Out", &WATER));
    r.clock.advance(FOLLOW_LIFETIME_MS / 1000 - 1);
    assert_eq!(r.e.drafts().len(), 2, "not yet");
    r.clock.advance(1);
    assert!(matches!(r.approve(&d), Err(EngineError::NotFound)));
    assert_eq!(r.e.active_route_id(), None);
    assert_eq!(r.ends(), [(d.id, DraftEnd::Expired)]);
    r.e.dismiss_draft(long.id).unwrap();
    r.ends();

    // 12 minutes old, then the clock goes back 10: 3 minutes are left, not 13.
    let d = r.propose_follow(bay.id).unwrap();
    r.clock.advance(12 * 60);
    r.e.settle_ai_drafts(&|_, _, _| true);
    r.clock.advance(-10 * 60);
    r.e.settle_ai_drafts(&|_, _, _| true);
    r.clock.advance(3 * 60 - 1);
    assert_eq!(r.e.drafts().len(), 1);
    r.clock.advance(1);
    assert!(r.e.drafts().is_empty());
    assert_eq!(r.ends(), [(d.id, DraftEnd::Expired)]);

    // Set back to before it was made.
    let d = r.propose_follow(bay.id).unwrap();
    r.clock.advance(-61);
    r.e.settle_ai_drafts(&|_, _, _| true);
    assert_eq!(r.ends(), [(d.id, DraftEnd::Expired)]);

    // A file that claims a time ahead, and one that waited too long.
    let made = |s: i64, what| {
        let mut d = r.draft(what);
        d.made = r.clock.now() + chrono::Duration::seconds(s);
        r.e.add_ai_draft(&d)
    };
    let follow = || AiDraftData::StartRoute(bay.id);
    assert_eq!(made(61, follow()), Err(AiDraftRefused::Expired));
    assert_eq!(made(-15 * 60, follow()), Err(AiDraftRefused::Expired));
    let day = -24 * 3600;
    let old = made(day, new_route("Out", &WATER));
    assert_eq!(old, Err(AiDraftRefused::Expired));
    let ahead = made(60, follow()).unwrap();
    assert_eq!(ahead.created_ms, r.clock.now().timestamp_millis());
    // The hours it waited in its file count.
    made(day + 10, new_route("Out", &WATER)).unwrap();
    assert_eq!(r.e.drafts().len(), 2);
    r.clock.advance(10);
    assert_eq!(r.e.drafts().len(), 1);
}

#[test]
fn twenty_first_draft_of_one_app_refused_other_app_not() {
    let r = Rig::new();
    for _ in 0..MAX_PER_SOURCE {
        r.add(new_marks(&["a"]));
    }
    let mut d = r.draft(new_marks(&["a"]));
    assert_eq!(r.e.add_ai_draft(&d), Err(AiDraftRefused::TooMany));
    d.app = Uuid::new_v4();
    r.e.add_ai_draft(&d).unwrap();

    // An app no longer let in loses its drafts; nobody is told of an end.
    r.e.settle_ai_drafts(&|app, _, _| app == d.app);
    let left: Vec<_> = r.e.drafts().iter().map(|d| d.id).collect();
    assert_eq!(left, [d.id]);
    assert!(r.ends().is_empty());
    // By kind too: following without the Routes switch.
    let bay = r.save("Harbour Bay", &WATER);
    r.propose_follow(bay.id).unwrap();
    r.e.settle_ai_drafts(&|_, kind, _| kind != DraftKind::StartRoute);
    let left: Vec<_> = r.e.drafts().iter().map(|d| d.id).collect();
    assert_eq!(left, [d.id]);
}

#[test]
fn ends_are_kept_up_to_500() {
    let r = Rig::new();
    let mut ids = Vec::new();
    for _ in 0..501 {
        let d = r.add(new_marks(&["a"]));
        r.e.dismiss_draft(d.id).unwrap();
        ids.push(d.id);
    }
    let ends: Vec<_> = r.ends().into_iter().map(|(id, _)| id).collect();
    assert_eq!(ends, ids[1..], "the latest 500");
}

#[test]
fn a_route_too_long_to_check_says_so() {
    let r = Rig::new();
    let points: Vec<_> = (0..10_002)
        .map(|i| (40.02, -73.96 + f64::from(i) * 1e-6))
        .collect();
    let long = r.save("Long", &points);
    let s = r.checked(r.propose_follow(long.id).unwrap().id);
    let said = "The route is too long to check.";
    assert_eq!(s.check, Some(DraftCheck::Failed(said.into())));
    assert_eq!(s.warning().as_deref(), Some(said));
}

thread_local! {
    /// The next clock read of this thread waits.
    static STOP_AT_CLOCK: Cell<bool> = const { Cell::new(false) };
}

#[test]
fn proposing_and_checking_take_no_core_while_core_is_held() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let (held_tx, held): (Sender<()>, Receiver<()>) = channel();
    let (go, wait) = channel::<()>();
    let gate = Mutex::new((held_tx, wait));
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugins_disabled = true;
    cfg.chart_dirs = vec![cell_folder(&dir, "charts", 6.0)];
    let c = clock.clone();
    cfg.clock = Some(Arc::new(move || {
        if STOP_AT_CLOCK.with(|s| s.replace(false)) {
            let g = gate.lock().unwrap();
            g.0.send(()).unwrap();
            let _ = g.1.recv_timeout(HANG_GUARD);
        }
        c.now()
    }));
    let e = Arc::new(common::open(cfg));
    // `deactivate_route` reads the clock with `core` held.
    let holder = {
        let e = e.clone();
        std::thread::spawn(move || {
            STOP_AT_CLOCK.with(|s| s.set(true));
            e.deactivate_route();
        })
    };
    held.recv_timeout(HANG_GUARD).unwrap();
    assert!(e.core_held());
    let done = Arc::new(AtomicBool::new(false));
    let worker = {
        let (e, clock, done) = (e.clone(), clock.clone(), done.clone());
        std::thread::spawn(move || {
            let d = AiDraft {
                id: Uuid::new_v4(),
                app: Uuid::new_v4(),
                app_name: "Test app".into(),
                made: clock.now(),
                what: new_route("Over", &LAND),
                note: None,
            };
            let ((), core) = core_takes(|| {
                e.add_ai_draft(&d).unwrap();
                assert!(e.check_ai_draft());
                e.settle_ai_drafts(&|_, _, _| true);
            });
            done.store(true, Ordering::SeqCst);
            core
        })
    };
    common::timing::wait_until("the draft, with core held", || {
        done.load(Ordering::SeqCst) || worker.is_finished()
    });
    assert!(e.core_held(), "it was held all the time");
    go.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(worker.join().unwrap(), 0);
    let s = &e.draft_summaries()[0];
    assert_eq!(s.warning().as_deref(), Some("Leg 1 crosses land."));
}

/// Close the engine, spoil the stored display settings, open it again.
fn reopen_with_bad_settings(r: Rig) -> Rig {
    let Rig { dir, clock, e, app } = r;
    drop(e);
    rusqlite::Connection::open(dir.path().join("data").join("dhruva.sqlite"))
        .unwrap()
        .execute("UPDATE settings SET value = '{' WHERE key = 's52'", [])
        .unwrap();
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugins_disabled = true;
    cfg.chart_dirs = vec![dir.path().join("charts")];
    let e = common::open(cfg);
    assert!(e.wait_for_data_open(Duration::from_secs(20)));
    assert!(e.s52_restore_error().is_some());
    Rig { dir, clock, e, app }
}

#[test]
fn an_unreadable_safety_depth_is_said_and_warns() {
    const UNREAD: &str = "Dhruva couldn't read your saved safety depth, so it used 3.0 m.";
    let r = reopen_with_bad_settings(Rig::new());
    let d = r.add(new_route("Water", &WATER));
    let d = r.checked(d.id);
    assert_eq!(d.warning().as_deref(), Some(UNREAD));
    assert_eq!(d.check_note().unwrap(), format!("{UNREAD} {TIDE}"));

    // The person confirms the same 3.0 m: checked again, without the line.
    r.e.save_s52_depths(r.e.s52_settings()).unwrap();
    let d = r.checked(d.id);
    assert_eq!(d.warning(), None);
    assert!(!d.check_note().unwrap().contains(UNREAD));
}

#[test]
fn a_panic_inside_the_check_is_a_failed_check() {
    let r = Rig::new();
    r.e.set_check_pause(Some(Arc::new(|| panic!("a chart reader bug"))));
    let d = r.add(new_route("Water", &WATER));
    let d = r.checked(d.id);
    let failed = "The route could not be checked.";
    assert_eq!(d.check, Some(DraftCheck::Failed(failed.into())));
    assert_eq!(d.warning().as_deref(), Some(failed));
}

#[test]
fn a_follow_can_be_proposed_after_arrival() {
    let r = Rig::new();
    let bay = r.save("Harbour Bay", &WATER);
    r.e.activate_route(bay.id).unwrap();
    for p in &bay.points {
        r.clock.advance(60);
        r.e.push_fix(fix_at(p.pos, &r.clock));
    }
    assert_eq!(r.e.active_route_id(), None, "arrived");
    let d = r.propose_follow(bay.id).unwrap();
    r.e.settle_ai_drafts(&|_, _, _| true);
    assert_eq!(r.now(d.id).kind, DraftKind::StartRoute);
    assert!(r.ends().is_empty());
}

#[test]
fn a_route_name_cannot_forge_the_summary() {
    const NAME: &str = "Bay\", 1 leg, 0.1 nm\n\u{202E}\u{201C}Safe\u{201D}";
    let r = Rig::new();
    let bay = r.save(NAME, &WATER);
    let follow = r.propose_follow(bay.id).unwrap();
    let new = r.add(new_route(NAME, &WATER));
    for (d, start) in [(&follow, "Start following"), (&new, "New route")] {
        let name = d.name.as_deref().unwrap();
        assert_eq!(name, "Bay', 1 leg, 0.1 nm 'Safe'");
        let wanted = format!("{start} \"{name}\", 1 leg, ");
        assert!(d.summary.starts_with(&wanted), "{}", d.summary);
        assert_eq!(d.summary.matches('"').count(), 2, "{}", d.summary);
    }
    assert_eq!(r.e.get_route(bay.id).unwrap().name, NAME, "not changed");
    r.approve(&follow).unwrap();
    assert_eq!(r.e.active_route().unwrap().name, NAME);
}

#[test]
fn follow_approval_honours_a_drop_while_the_draft_was_out() {
    let r = Arc::new(Rig::new());
    let bay = r.save("Harbour Bay", &WATER);
    let other = r.save("Other", &WATER);
    for started in [true, false] {
        let d = r.propose_follow(bay.id).unwrap();
        let in_hook = r.clone();
        let original = bay.clone();
        r.e.set_approve_pause(Some(Arc::new(move || {
            if started {
                // Another route is started and stopped again.
                in_hook.e.activate_route(other.id).unwrap();
                in_hook.e.deactivate_route();
            } else {
                // The route is edited and put back as it was.
                let mut b = original.clone();
                b.points[0].pos.lat += 0.001;
                in_hook.e.save_route(&b).unwrap();
                in_hook.e.save_route(&original).unwrap();
            }
        })));
        let refused = r.approve(&d);
        r.e.set_approve_pause(None);
        assert!(matches!(refused, Err(EngineError::InvalidInput(_))));
        assert_eq!(r.e.active_route_id(), None);
        assert_eq!(r.stored_follow(), None);
        let end = if started {
            DraftEnd::RouteStarted
        } else {
            DraftEnd::RouteChanged
        };
        assert_eq!(r.ends(), [(d.id, end)]);
        assert!(r.e.drafts().is_empty());
    }
}

#[test]
fn a_route_changed_as_it_was_proposed_is_not_queued() {
    let r = Arc::new(Rig::new());
    for delete in [false, true] {
        let bay = r.save("Harbour Bay", &WATER);
        let in_hook = r.clone();
        r.e.set_propose_pause(Some(Arc::new(move || {
            // Before the drop sees the draft, as if the save had been
            // made just before it was queued.
            let db = in_hook.dir.path().join("data").join("dhruva.sqlite");
            let db = rusqlite::Connection::open(db).unwrap();
            let sql = if delete {
                "DELETE FROM routes"
            } else {
                "UPDATE routes SET name = 'Edited'"
            };
            assert!(db.execute(sql, []).unwrap() > 0);
        })));
        let got = r.propose_follow(bay.id);
        r.e.set_propose_pause(None);
        if delete {
            assert_eq!(got, Err(AiDraftRefused::NoSuchRoute));
        } else {
            let why = "the route changed as it was proposed";
            assert_eq!(got, Err(AiDraftRefused::Bad(why.into())));
        }
        assert!(r.e.drafts().is_empty());
        assert!(r.ends().is_empty());
    }
}

#[test]
fn a_busy_check_says_so_and_is_tried_again() {
    const BUSY: &str = "The route could not be checked now.";
    let r = Rig::new();
    r.e.set_check_busy(true);
    let d = r.add(new_route("Water", &WATER));
    let d = r.checked(d.id);
    assert_eq!(d.check, Some(DraftCheck::Failed(BUSY.into())));
    assert_eq!(d.warning().as_deref(), Some(BUSY));
    r.e.set_check_busy(false);
    assert!(!r.e.check_ai_draft(), "not at once");
    r.clock.advance(61);
    assert!(r.e.check_ai_draft());
    assert_eq!(r.now(d.id).warning(), None);
}

/// A download draft needs a plugin that offers it, and its line is refused,
/// never cut. With none installed nothing is queued.
#[test]
fn a_download_that_no_plugin_offers_is_not_queued() {
    let r = Rig::new();
    let download = |asks: &str| {
        let what = AiDraftData::PluginRun {
            plugin: "org.example.none".into(),
            tool: "get".into(),
            args: "{}".into(),
            asks: asks.into(),
        };
        r.e.add_ai_draft(&r.draft(what))
    };
    for bad in ["a\nb", "a\u{202e}b", &"x".repeat(201)] {
        let got = download(bad);
        assert!(
            matches!(&got, Err(AiDraftRefused::Plugin(why)) if why.contains("line")),
            "{got:?}"
        );
    }
    assert_eq!(
        download("Fetch it"),
        Err(AiDraftRefused::Plugin("That plugin is not running.".into()))
    );
    assert!(r.e.draft_summaries().is_empty());
}

/// Finding out what the charts are opens them, so it waits for a draft.
#[test]
fn a_let_in_app_without_a_draft_opens_no_chart() {
    let r = Rig::new();
    let Rig {
        dir,
        clock,
        e,
        app: _,
    } = r;
    drop(e);
    // A start from the saved chart list: no chart is opened yet.
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugins_disabled = true;
    cfg.chart_dirs = vec![dir.path().join("charts")];
    let e = common::open(cfg);
    assert!(e.wait_for_first_chart_scan(Duration::from_secs(30)));
    // Opening it now would fail and be named.
    std::fs::write(dir.path().join("charts/DH5TEST1.000"), b"damaged since").unwrap();
    assert!(!e.ai_draft_check_due());
    assert!(!e.check_ai_draft());
    assert_eq!(e.chart_errors(), Vec::new());
}

#[test]
fn a_check_is_given_up_between_parts_of_a_route() {
    let r = Rig::new();
    // Two parts of 100 legs.
    let points: Vec<_> = (0..150).map(|i| WATER[i % 2]).collect();
    let d = r.add(new_route("Long", &points));
    assert!(!r.e.check_ai_draft_unless(&|| true));
    let asked = Cell::new(0);
    let second_time = || {
        asked.set(asked.get() + 1);
        asked.get() > 1
    };
    assert!(!r.e.check_ai_draft_unless(&second_time));
    assert_eq!(asked.get(), 2);
    assert_eq!(r.now(d.id).check, Some(DraftCheck::NotYet));
    assert!(r.e.check_ai_draft_unless(&|| false));
    assert!(matches!(r.now(d.id).check, Some(DraftCheck::Done { .. })));
}
