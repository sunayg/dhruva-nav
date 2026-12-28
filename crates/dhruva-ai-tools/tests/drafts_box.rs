// SPDX-License-Identifier: GPL-3.0-or-later

//! Drafts that wait as files: nothing but what `put` wrote, unchanged and in
//! time, is ever offered.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use dhruva_ai_tools::drafts_box::{
    BoxError, BoxPoint, DraftBox, DraftState, ENDED, EXPIRED, Proposal, apps_with_drafts,
    remove_box,
};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

const KEY: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const OTHER_KEY: &str = "2222222222222222222222222222222222222222222222222222222222222222";

fn now() -> DateTime<Utc> {
    "2026-12-28T10:00:00Z".parse().unwrap()
}

fn after(secs: i64) -> DateTime<Utc> {
    now() + TimeDelta::seconds(secs)
}

fn point(n: usize) -> BoxPoint {
    BoxPoint {
        lat_deg: 10.0 + n as f64 * 0.001,
        lon_deg: -61.123456789,
        name: Some(format!("P{n}")),
    }
}

fn route(name: &str) -> Proposal {
    Proposal::Route {
        name: name.to_string(),
        points: vec![point(1), point(2)],
    }
}

fn app_folder(own: &Path, app: Uuid) -> PathBuf {
    own.join("drafts").join(app.to_string())
}

fn waiting_file(own: &Path, app: Uuid, id: Uuid) -> PathBuf {
    app_folder(own, app).join(format!("{id}.json"))
}

/// A private file holding `body`, signed as `put` signs it.
fn signed(path: &Path, key: &str, body: &str) {
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).unwrap();
    mac.update(b"dhruva-ai-draft-1");
    mac.update(body.as_bytes());
    let mac: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let file = serde_json::json!({ "body": body, "mac": mac });
    fs::write(path, file.to_string()).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn body(id: Uuid, proposal: serde_json::Value, note: Option<String>) -> String {
    serde_json::json!({
        "v": 1, "id": id, "made": now(), "proposal": proposal, "note": note,
    })
    .to_string()
}

fn marks(n: usize) -> serde_json::Value {
    let mark = serde_json::json!({"lat_deg": 1.0, "lon_deg": 2.0, "name": "m"});
    serde_json::json!({"marks": {"marks": vec![mark; n]}})
}

#[test]
fn put_read_end_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    let drafts = DraftBox::at(dir.path(), app);
    assert!(drafts.waiting().is_empty());
    assert!(drafts.lines(KEY, now()).is_empty());
    assert!(apps_with_drafts(dir.path()).is_empty());

    let proposal = route("Home");
    let id = drafts.put(KEY, &proposal, Some("calm"), now()).unwrap();
    assert_eq!(drafts.waiting(), [id]);
    assert_eq!(apps_with_drafts(dir.path()), [app]);
    let read = drafts.read(id, KEY, after(5)).unwrap();
    assert_eq!((read.id, read.made), (id, now()));
    assert_eq!(read.note.as_deref(), Some("calm"));
    let Proposal::Route { name, points } = read.proposal else {
        panic!("not a route");
    };
    assert_eq!((name.as_str(), points.len()), ("Home", 2));
    assert!((points[1].lat_deg - 10.002).abs() < 1e-9);
    let meta = fs::metadata(waiting_file(dir.path(), app, id)).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);

    let line = &drafts.lines(KEY, after(5))[0];
    assert_eq!(
        (line.id, line.made, line.state),
        (id, Some(now()), DraftState::Waiting)
    );
    assert_eq!(line.what, "Route “Home” (2 points)");

    let saved = [Uuid::new_v4(), Uuid::new_v4()];
    drafts.end(id, DraftState::Approved, &saved, None).unwrap();
    assert!(drafts.waiting().is_empty());
    assert!(!waiting_file(dir.path(), app, id).exists());
    assert!(drafts.read(id, KEY, after(5)).is_err());
    let line = &drafts.lines(KEY, after(5))[0];
    assert_eq!(
        (line.id, line.made, line.state),
        (id, Some(now()), DraftState::Approved)
    );
    assert_eq!(line.what, "Route “Home” (2 points)");
    assert_eq!(
        (line.saved.as_slice(), line.why.as_deref()),
        (&saved[..], None)
    );

    // Newest first, and marks and follow drafts read back too.
    let route = Uuid::new_v4();
    let follow = drafts
        .put(KEY, &Proposal::Follow { route }, None, after(10))
        .unwrap();
    let marked = drafts
        .put(
            KEY,
            &Proposal::Marks {
                marks: vec![point(1)],
            },
            None,
            after(20),
        )
        .unwrap();
    let lines = drafts.lines(KEY, after(30));
    let ids: Vec<Uuid> = lines.iter().map(|l| l.id).collect();
    assert_eq!(ids, [marked, follow, id]);
    assert_eq!(lines[0].what, "1 mark");
    assert_eq!(lines[1].what, "Follow a saved route");

    drafts.take_back(follow).unwrap();
    drafts.take_back(follow).unwrap();
    assert_eq!(drafts.waiting(), [marked]);
    assert_eq!(drafts.lines(KEY, after(30)).len(), 2);

    remove_box(dir.path(), app).unwrap();
    remove_box(dir.path(), app).unwrap();
    assert!(!app_folder(dir.path(), app).exists());
    assert!(apps_with_drafts(dir.path()).is_empty());
    // A late answer does not bring the folder back.
    let _ = drafts.end(marked, DraftState::Dismissed, &[], None);
    assert!(!app_folder(dir.path(), app).exists());
}

#[test]
fn only_the_last_50_ends_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let drafts = DraftBox::at(dir.path(), Uuid::new_v4());
    let mut ids = Vec::new();
    for n in 0..55 {
        let id = drafts
            .put(KEY, &route(&n.to_string()), None, now())
            .unwrap();
        drafts.end(id, DraftState::Dismissed, &[], None).unwrap();
        ids.push(id);
    }
    let lines = drafts.lines(KEY, now());
    assert_eq!(lines.len(), 50);
    assert!(lines.iter().any(|l| l.id == ids[54]));
}

#[test]
fn the_same_proposal_twice_is_one_draft() {
    let dir = tempfile::tempdir().unwrap();
    let drafts = DraftBox::at(dir.path(), Uuid::new_v4());
    let first = drafts.put(KEY, &route("A"), Some("n"), now()).unwrap();
    assert_eq!(
        drafts.put(KEY, &route("A"), Some("n"), after(60)).unwrap(),
        first
    );
    assert_eq!(drafts.waiting(), [first]);
    assert_ne!(
        drafts.put(KEY, &route("A"), None, after(60)).unwrap(),
        first
    );
    assert_ne!(
        drafts.put(KEY, &route("B"), Some("n"), after(60)).unwrap(),
        first
    );
    assert_eq!(drafts.waiting().len(), 3);
    // One that has ended may be proposed again.
    drafts.end(first, DraftState::Dismissed, &[], None).unwrap();
    assert_ne!(
        drafts.put(KEY, &route("A"), Some("n"), after(60)).unwrap(),
        first
    );
}

#[test]
fn damaged_huge_old_ahead_changed_linked_or_open_files_are_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    let drafts = DraftBox::at(dir.path(), app);
    let good = drafts.put(KEY, &route("Good"), None, now()).unwrap();
    let good_path = waiting_file(dir.path(), app, good);
    let text = fs::read_to_string(&good_path).unwrap();

    let refused = |make: &dyn Fn(Uuid, &Path)| -> String {
        let id = Uuid::new_v4();
        make(id, &waiting_file(dir.path(), app, id));
        let why = drafts.read(id, KEY, after(5)).err().unwrap();
        let line = drafts.lines(KEY, after(5));
        let line = line.iter().find(|l| l.id == id).unwrap();
        assert_eq!(line.state, DraftState::Refused);
        assert_eq!(line.why.as_deref(), Some(why.as_str()));
        // Nothing from a file that was refused is shown.
        assert_eq!((line.what.as_str(), line.made), ("Draft", None));
        fs::remove_file(waiting_file(dir.path(), app, id))
            .or_else(|_| fs::remove_dir(waiting_file(dir.path(), app, id)))
            .unwrap();
        why
    };
    let private = |path: &Path, bytes: &[u8]| {
        fs::write(path, bytes).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    };

    assert_eq!(refused(&|_, p| private(p, b"{")), "The file is damaged.");
    assert_eq!(refused(&|_, p| private(p, b"")), "The file is damaged.");
    assert_eq!(
        refused(&|_, p| private(p, &vec![b' '; 256 * 1024 + 1])),
        "The file is too big."
    );
    assert_eq!(
        refused(&|_, p| private(p, text.replace("Good", "Evil").as_bytes())),
        "The file was changed, or belongs to another app."
    );
    let extra = text.replacen('{', "{\"approved\":true,", 1);
    assert_eq!(
        refused(&|_, p| private(p, extra.as_bytes())),
        "The file is damaged."
    );
    assert_eq!(
        refused(&|_, p| symlink(&good_path, p).unwrap()),
        "It is not a plain file."
    );
    assert_eq!(
        refused(&|_, p| fs::create_dir(p).unwrap()),
        "It is not a plain file."
    );
    assert_eq!(
        refused(&|_, p| {
            let status = Command::new("mkfifo").arg(p).status().unwrap();
            assert!(status.success());
        }),
        "It is not a plain file."
    );
    assert_eq!(
        refused(&|_, p| {
            fs::write(p, &text).unwrap();
            fs::set_permissions(p, fs::Permissions::from_mode(0o644)).unwrap();
        }),
        "Others can read or change the file."
    );
    // Rightly signed, and still not fit.
    assert_eq!(
        refused(&|_, p| signed(p, KEY, &body(Uuid::new_v4(), marks(1), None))),
        "The file's name does not match what is in it."
    );
    let unknown = |id: Uuid| body(id, marks(1), None).replacen('{', "{\"approved\":true,", 1);
    assert_eq!(
        refused(&|id, p| signed(p, KEY, &unknown(id))),
        "The file is damaged."
    );
    for count in [0, 201] {
        assert_eq!(
            refused(&|id, p| signed(p, KEY, &body(id, marks(count), None))),
            "A draft takes 1 to 200 marks."
        );
    }
    for count in [1, 501] {
        let route = serde_json::json!({"route": {"name": "r", "points": vec![point(1); count]}});
        assert_eq!(
            refused(&|id, p| signed(p, KEY, &body(id, route.clone(), None))),
            "A route takes 2 to 500 points."
        );
    }
    let off =
        serde_json::json!({"marks": {"marks": [{"lat_deg": 91.0, "lon_deg": 0.0, "name": null}]}});
    assert_eq!(
        refused(&|id, p| signed(p, KEY, &body(id, off.clone(), None))),
        "A position is not on the Earth."
    );
    assert_eq!(
        refused(&|id, p| signed(p, KEY, &body(id, marks(1), Some("é".repeat(301))))),
        "The note is over 300 characters."
    );

    // The limits themselves pass, when read and when put.
    let id = Uuid::new_v4();
    let note = Some("é".repeat(300));
    signed(
        &waiting_file(dir.path(), app, id),
        KEY,
        &body(id, marks(200), note),
    );
    assert!(drafts.read(id, KEY, after(5)).is_ok());
    for bad in [
        drafts.put(KEY, &Proposal::Marks { marks: vec![] }, None, now()),
        drafts.put(KEY, &route("x"), Some(&"é".repeat(301)), now()),
        drafts.put(
            KEY,
            &Proposal::Marks {
                marks: vec![BoxPoint {
                    lat_deg: f64::NAN,
                    lon_deg: 0.0,
                    name: None,
                }],
            },
            None,
            now(),
        ),
        drafts.put(KEY, &route(&"x".repeat(300_000)), None, now()),
        drafts.put("not a hash", &route("x"), None, now()),
    ] {
        assert!(matches!(bad, Err(BoxError::Bad(_))), "{bad:?}");
    }

    // Age: 24 hours, or 15 minutes for a follow draft.
    let day = 24 * 60 * 60;
    assert!(drafts.read(good, KEY, after(day)).is_ok());
    assert_eq!(
        drafts.read(good, KEY, after(day + 1)).err().unwrap(),
        EXPIRED
    );
    let follow = drafts
        .put(
            KEY,
            &Proposal::Follow {
                route: Uuid::new_v4(),
            },
            None,
            now(),
        )
        .unwrap();
    assert!(drafts.read(follow, KEY, after(15 * 60)).is_ok());
    assert_eq!(
        drafts.read(follow, KEY, after(15 * 60 + 1)).err().unwrap(),
        EXPIRED
    );
    let lines = drafts.lines(KEY, after(day + 1));
    let line = lines.iter().find(|l| l.id == good).unwrap();
    assert_eq!(line.state, DraftState::Expired);
    assert_eq!(line.what, "Route “Good” (2 points)");
    // Dated ahead: a minute is a clock's error, more is not.
    assert!(drafts.read(good, KEY, after(-60)).is_ok());
    assert_eq!(
        drafts.read(good, KEY, after(-61)).err().unwrap(),
        "It is dated ahead of the clock."
    );
}

#[test]
fn a_file_moved_from_another_app_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let theirs = DraftBox::at(dir.path(), a);
    let mine = DraftBox::at(dir.path(), b);
    let id = theirs.put(KEY, &route("Secret"), None, now()).unwrap();
    mine.put(OTHER_KEY, &route("Mine"), None, now()).unwrap();
    fs::copy(
        waiting_file(dir.path(), a, id),
        waiting_file(dir.path(), b, id),
    )
    .unwrap();
    assert_eq!(
        mine.read(id, OTHER_KEY, now()).err().unwrap(),
        "The file was changed, or belongs to another app."
    );
    let lines = mine.lines(OTHER_KEY, now());
    assert!(lines.iter().all(|l| !l.what.contains("Secret")));
    // Nor does ending it as refused copy anything out of it.
    mine.end(id, DraftState::Refused, &[], Some("changed"))
        .unwrap();
    let lines = mine.lines(OTHER_KEY, now());
    assert!(lines.iter().all(|l| !l.what.contains("Secret")));
    let line = lines.iter().find(|l| l.id == id).unwrap();
    assert_eq!(
        (line.what.as_str(), line.made, line.state),
        ("Draft", None, DraftState::Refused)
    );
}

#[test]
fn twenty_first_is_refused_and_expired_ones_do_not_count() {
    let dir = tempfile::tempdir().unwrap();
    let drafts = DraftBox::at(dir.path(), Uuid::new_v4());
    let ids: Vec<Uuid> = (0..20)
        .map(|n| {
            drafts
                .put(KEY, &route(&n.to_string()), None, now())
                .unwrap()
        })
        .collect();
    let more = drafts.put(KEY, &route("more"), None, now());
    assert!(matches!(more, Err(BoxError::TooMany)), "{more:?}");
    // The same one again is still the same one.
    assert_eq!(drafts.put(KEY, &route("3"), None, now()).unwrap(), ids[3]);
    // Another app has its own 20.
    let other = DraftBox::at(dir.path(), Uuid::new_v4());
    other.put(OTHER_KEY, &route("more"), None, now()).unwrap();

    let later = after(24 * 60 * 60 + 1);
    let new = drafts.put(KEY, &route("more"), None, later).unwrap();
    // One call ends 5 of the old ones at most.
    assert!(drafts.waiting().contains(&new));
    assert_eq!(drafts.waiting().len(), 16);
    let lines = drafts.lines(KEY, later);
    let expired = lines.iter().filter(|l| l.state == DraftState::Expired);
    assert_eq!(expired.count(), 20);
    for n in 0..3 {
        drafts
            .put(KEY, &route(&format!("after {n}")), None, later)
            .unwrap();
    }
    assert_eq!(drafts.waiting().len(), 4);
}

#[test]
fn days_of_old_drafts_do_not_hide_the_waiting_ones() {
    let dir = tempfile::tempdir().unwrap();
    let drafts = DraftBox::at(dir.path(), Uuid::new_v4());
    for day in 0..5 {
        let then = after(day * 25 * 60 * 60);
        for n in 0..20 {
            drafts
                .put(KEY, &route(&format!("{day}-{n}")), None, then)
                .unwrap();
        }
        assert_eq!(drafts.waiting().len(), 20);
        let more = drafts.put(KEY, &route("more"), None, then);
        assert!(matches!(more, Err(BoxError::TooMany)), "{more:?}");
    }
}

#[test]
fn ended_and_waiting_together_is_ended() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    let drafts = DraftBox::at(dir.path(), app);
    let id = drafts.put(KEY, &route("A"), None, now()).unwrap();
    let path = waiting_file(dir.path(), app, id);
    let kept = fs::read(&path).unwrap();
    drafts.end(id, DraftState::Approved, &[], None).unwrap();
    // As after a crash between the two.
    fs::write(&path, kept).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(drafts.waiting().is_empty());
    assert!(drafts.read(id, KEY, now()).is_err());
    let lines = drafts.lines(KEY, now());
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].state, DraftState::Approved);
    assert_ne!(drafts.put(KEY, &route("A"), None, now()).unwrap(), id);
}

#[test]
fn thousands_of_files_are_not_all_read() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    let drafts = DraftBox::at(dir.path(), app);
    drafts.put(KEY, &route("A"), None, now()).unwrap();
    let folder = app_folder(dir.path(), app);
    for _ in 0..30 {
        let pipe = folder.join(format!("{}.json", Uuid::new_v4()));
        let status = Command::new("mkfifo").arg(pipe).status().unwrap();
        assert!(status.success());
        let large = folder.join(format!("{}.json", Uuid::new_v4()));
        let file = fs::File::create(&large).unwrap();
        file.set_len(50_000_000).unwrap();
        fs::set_permissions(&large, fs::Permissions::from_mode(0o600)).unwrap();
    }
    for n in 0..2500 {
        fs::write(folder.join(format!("junk{n}.json")), "x").unwrap();
        fs::write(folder.join(format!("{}.json", Uuid::new_v4())), "x").unwrap();
        if n < 100 {
            fs::write(folder.join(format!("{}.end.json", Uuid::new_v4())), "x").unwrap();
        }
    }
    let start = Instant::now();
    let ids = drafts.waiting();
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(ids.len(), 40);
    assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 40);
    let start = Instant::now();
    assert!(drafts.lines(KEY, now()).len() <= 90);
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_pruned_end_never_brings_its_draft_back() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    let drafts = DraftBox::at(dir.path(), app);
    let id = drafts.put(KEY, &route("Old"), None, now()).unwrap();
    let path = waiting_file(dir.path(), app, id);
    let kept = fs::read(&path).unwrap();
    drafts.end(id, DraftState::Approved, &[], None).unwrap();
    // As after a crash between the two, and long ago.
    fs::write(&path, kept).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let marker = app_folder(dir.path(), app).join(format!("{id}.end.json"));
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    let file = fs::File::options().write(true).open(&marker).unwrap();
    file.set_modified(long_ago).unwrap();
    for _ in 0..60 {
        drafts
            .end(Uuid::new_v4(), DraftState::Dismissed, &[], None)
            .unwrap();
    }
    assert!(!marker.exists());
    assert!(drafts.waiting().is_empty());

    // A waiting file that can't be removed keeps its marker.
    let stuck = Uuid::new_v4();
    drafts.end(stuck, DraftState::Dismissed, &[], None).unwrap();
    fs::create_dir(waiting_file(dir.path(), app, stuck)).unwrap();
    let marker = app_folder(dir.path(), app).join(format!("{stuck}.end.json"));
    let file = fs::File::options().write(true).open(&marker).unwrap();
    file.set_modified(long_ago).unwrap();
    for _ in 0..60 {
        drafts
            .end(Uuid::new_v4(), DraftState::Dismissed, &[], None)
            .unwrap();
    }
    assert!(marker.exists());
    assert!(drafts.waiting().is_empty());
}

#[test]
fn a_later_end_never_overwrites_an_earlier_one() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    let drafts = DraftBox::at(dir.path(), app);
    let state = |id: Uuid| {
        let lines = drafts.lines(KEY, now());
        lines.into_iter().find(|l| l.id == id).unwrap()
    };
    let saved = [Uuid::new_v4()];
    let id = drafts.put(KEY, &route("A"), None, now()).unwrap();
    let path = waiting_file(dir.path(), app, id);
    let kept = fs::read(&path).unwrap();
    drafts.end(id, DraftState::Approved, &saved, None).unwrap();
    fs::write(&path, kept).unwrap();
    drafts
        .end(id, DraftState::Refused, &[], Some("late"))
        .unwrap();
    assert!(!path.exists());
    let line = state(id);
    assert_eq!(
        (line.state, line.saved.as_slice(), line.why),
        (DraftState::Approved, &saved[..], None)
    );
    assert_eq!(line.what, "Route “A” (2 points)");
    assert_eq!(drafts.read(id, KEY, now()).err().unwrap(), ENDED);

    // What a person did beats "too old", and only that.
    for after_expiry in [DraftState::Approved, DraftState::RouteStarted] {
        let id = drafts.put(KEY, &route("B"), None, now()).unwrap();
        drafts.end(id, DraftState::Expired, &[], None).unwrap();
        drafts.end(id, DraftState::Refused, &[], None).unwrap();
        assert_eq!(state(id).state, DraftState::Expired);
        drafts.end(id, after_expiry, &saved, None).unwrap();
        let line = state(id);
        assert_eq!((line.state, line.saved.len()), (after_expiry, 1));
        assert_eq!(line.what, "Route “B” (2 points)");
    }
}

/// The other half of `two_processes_race_for_the_20th_draft`.
#[test]
fn racing_child() {
    let Some(folder) = std::env::var_os("DHRUVA_DRAFTS_RACE") else {
        return;
    };
    let folder = PathBuf::from(folder);
    let app = std::env::var("DHRUVA_DRAFTS_APP").unwrap().parse().unwrap();
    let who = std::env::var("DHRUVA_DRAFTS_WHO").unwrap();
    let drafts = DraftBox::at(&folder, app);
    fs::write(folder.join(format!("ready{who}")), "").unwrap();
    while !folder.join("go").exists() {
        std::thread::yield_now();
    }
    let said = match drafts.put(KEY, &route(&who), None, now()) {
        Ok(_) => "made",
        Err(BoxError::TooMany) => "too many",
        Err(e) => panic!("{e}"),
    };
    fs::write(folder.join(format!("said{who}")), said).unwrap();
}

#[test]
fn two_processes_race_for_the_20th_draft() {
    for _ in 0..10 {
        let dir = tempfile::tempdir().unwrap();
        let app = Uuid::new_v4();
        let drafts = DraftBox::at(dir.path(), app);
        for n in 0..19 {
            drafts
                .put(KEY, &route(&n.to_string()), None, now())
                .unwrap();
        }
        let racers = ["a", "b"].map(|who| {
            Command::new(std::env::current_exe().unwrap())
                .args(["racing_child", "--exact"])
                .env("DHRUVA_DRAFTS_RACE", dir.path())
                .env("DHRUVA_DRAFTS_APP", app.to_string())
                .env("DHRUVA_DRAFTS_WHO", who)
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        });
        let start = Instant::now();
        while !["readya", "readyb"]
            .iter()
            .all(|f| dir.path().join(f).exists())
        {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        fs::write(dir.path().join("go"), "").unwrap();
        for mut racer in racers {
            assert!(racer.wait().unwrap().success());
        }
        let mut said = ["saida", "saidb"].map(|f| fs::read_to_string(dir.path().join(f)).unwrap());
        said.sort();
        assert_eq!(said, ["made", "too many"]);
        assert_eq!(drafts.waiting().len(), 20);
    }
}

/// The other half of `killed_while_writing_leaves_no_half_draft`.
#[test]
fn writing_child() {
    let Some(folder) = std::env::var_os("DHRUVA_DRAFTS_CHILD") else {
        return;
    };
    let app = std::env::var("DHRUVA_DRAFTS_APP").unwrap().parse().unwrap();
    let drafts = DraftBox::at(Path::new(&folder), app);
    let long = "x".repeat(100_000);
    for n in 0..=i32::MAX {
        let id = drafts
            .put(KEY, &route(&format!("{long}{n}")), None, now())
            .unwrap();
        if n % 3 == 0 {
            drafts.end(id, DraftState::Dismissed, &[], None).unwrap();
        } else {
            drafts.take_back(id).unwrap();
        }
    }
}

#[test]
fn killed_while_writing_leaves_no_half_draft() {
    let dir = tempfile::tempdir().unwrap();
    let app = Uuid::new_v4();
    let drafts = DraftBox::at(dir.path(), app);
    for round in 0..20 {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["writing_child", "--exact"])
            .env("DHRUVA_DRAFTS_CHILD", dir.path())
            .env("DHRUVA_DRAFTS_APP", app.to_string())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !app_folder(dir.path(), app).exists() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(5 + round * 3));
        child.kill().unwrap();
        child.wait().unwrap();
        for id in drafts.waiting() {
            drafts.read(id, KEY, now()).unwrap();
            drafts.take_back(id).unwrap();
        }
    }
    // The next proposal clears away what was left half written.
    drafts.put(KEY, &route("after"), None, now()).unwrap();
    let left: Vec<_> = fs::read_dir(app_folder(dir.path(), app))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".tmp"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_download_draft_keeps_its_args_and_lasts_15_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let drafts = DraftBox::at(dir.path(), Uuid::new_v4());
    let download = |args: serde_json::Value| Proposal::PluginRun {
        plugin: "org.example.weather".into(),
        tool: "download".into(),
        args,
    };
    let p = download(serde_json::json!({"area": "north", "days": [1, 2.5]}));
    let id = drafts.put(KEY, &p, Some("please"), now()).unwrap();
    let waiting = drafts.read(id, KEY, after(15 * 60)).unwrap();
    assert_eq!(waiting.proposal, p);
    assert_eq!(
        drafts.read(id, KEY, after(15 * 60 + 1)).err().unwrap(),
        EXPIRED
    );
    // As values in the file, not as text inside text.
    let file = fs::read_to_string(waiting_file(dir.path(), app_id(dir.path()), id)).unwrap();
    let body: serde_json::Value = serde_json::from_str(&file).unwrap();
    let body: serde_json::Value = serde_json::from_str(body["body"].as_str().unwrap()).unwrap();
    assert_eq!(body["proposal"]["plugin_run"]["args"]["area"], "north");

    let big = serde_json::json!({"a": "x".repeat(8 * 1024)});
    for args in [big, serde_json::json!([1]), serde_json::json!("text")] {
        let bad = drafts.put(KEY, &download(args), None, now());
        assert!(matches!(bad, Err(BoxError::Bad(_))), "{bad:?}");
    }
    let nameless = Proposal::PluginRun {
        plugin: String::new(),
        tool: "download".into(),
        args: serde_json::json!({}),
    };
    let bad = drafts.put(KEY, &nameless, None, now());
    assert!(matches!(bad, Err(BoxError::Bad(_))), "{bad:?}");
}

/// The one app with a folder in `own`.
fn app_id(own: &Path) -> Uuid {
    apps_with_drafts(own)[0]
}
