// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Tools for AI apps under the kit (needs `scripts/build-plugins.sh`).

mod common;

use common::*;
use dhruva_plugin_testkit::{CallError, Kit, Permission};
use serde_json::{Value, json};
use std::time::Duration;

const ALL: &[Permission] = &[
    Permission::Position,
    Permission::RoutesRead,
    Permission::Notices,
    Permission::Propose,
    Permission::Files,
    Permission::Network,
    Permission::FieldsRead,
];

const REPLIES: &str = r#"[
  { "request": { "url": "https://example.org/touch" }, "reply": { "body": "1" } },
  { "request": { "url": "https://example.org/w" }, "reply": { "body": "101325" } }
]"#;

/// `assist-probe` with every permission, room for files, one saved forecast.
fn probe(dir: &std::path::Path) -> Kit {
    std::fs::write(dir.join("forecast-a"), "100000").unwrap();
    plugin("assist-probe")
        .permissions(ALL)
        .data_dir(dir)
        .recorded_replies(REPLIES)
        .picked_file("p.txt", vec![1])
        .start()
        .expect("assist-probe starts")
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("dhruva-kit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn files(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read_to_string(e.path()).unwrap(),
            )
        })
        .collect();
    v.sort();
    v
}

fn parsed(r: Result<String, CallError>) -> Value {
    serde_json::from_str(&r.expect("an answer")).expect("JSON")
}

fn failed(r: Result<String, CallError>) -> String {
    match r {
        Err(CallError::Failed(t)) => t,
        other => panic!("{other:?}"),
    }
}

const GET: &str = r#"{"url":"https://example.org/w"}"#;

#[test]
fn the_tools_are_listed_and_a_reading_one_runs() {
    let dir = temp("list");
    let mut kit = probe(&dir);
    let names: Vec<_> = kit.assist_tools().iter().map(|t| t.name.clone()).collect();
    assert_eq!(names, ["echo", "slow", "stubborn", "touch", "field", "get"]);
    let got = parsed(kit.assist_run("field", "{}"));
    assert_eq!(got["value"], json!(100000.0));
    assert_eq!(
        parsed(kit.assist_run("slow", r#"{"ms":30}"#)),
        json!({ "waited_ms": 30 })
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_kit_refuses_what_a_run_may_not_do() {
    let dir = temp("refuse");
    let mut kit = probe(&dir);
    let see = |kit: &Kit| {
        (
            files(&dir),
            format!("{:?}", kit.published_fields()),
            kit.notices().len(),
        )
    };
    let before = see(&kit);
    let got = parsed(kit.assist_run("touch", "{}"));
    let got = got.as_object().unwrap();
    assert_eq!(got.len(), 19, "{got:?}");
    for (what, result) in got {
        assert_eq!(result, "NotAllowed", "{what}");
    }
    assert_eq!(see(&kit), before);
    assert!(kit.drafts().is_empty());
    assert!(kit.unrecorded_fetches().is_empty());
    // The same holds while the plugin words the question for a person.
    assert!(kit.assist_ask("get", GET).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_approved_run_may_fetch_and_store() {
    let dir = temp("approved");
    let mut kit = probe(&dir);
    assert_eq!(
        kit.assist_ask("get", GET).unwrap(),
        "Get a forecast from https://example.org/w (at most 4 kB)"
    );
    // Without a person's yes it does not run at all.
    let why = failed(kit.assist_run("get", GET));
    assert!(why.contains("assist_run_approved"), "{why}");
    assert_eq!(files(&dir).len(), 1);

    assert_eq!(
        parsed(kit.assist_run_approved("get", GET)),
        json!({ "status": 200, "saved": "forecast-got" })
    );
    assert!(files(&dir).contains(&("forecast-got".to_string(), "101325".to_string())));
    let fields = kit.published_fields();
    assert!(
        fields.iter().any(|f| f.dataset == "forecast-got"),
        "{fields:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_approved_run_may_still_not_propose_or_pick_a_file() {
    let dir = temp("approved-try");
    let mut kit = probe(&dir);
    let got = parsed(kit.assist_run_approved("get", r#"{"try":true}"#));
    assert_eq!(
        got,
        json!({ "propose": "NotAllowed", "pick_file": "NotAllowed", "notice": "ok" })
    );
    assert!(kit.drafts().is_empty());
    assert_eq!(kit.notices().len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn panel_and_layers_are_the_same_after_a_run() {
    let dir = temp("panel");
    let mut kit = probe(&dir);
    let see = |kit: &Kit| {
        (
            kit.panel("main"),
            kit.layer("probe"),
            kit.layer_replacements("probe"),
        )
    };
    let before = see(&kit);
    assert!(before.0.is_some() && before.1.is_some());
    kit.assist_run("touch", "{}").unwrap();
    assert_eq!(see(&kit), before);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_kit_holds_a_run_to_the_engines_rules() {
    let dir = temp("rules");
    let mut kit = probe(&dir);
    assert!(matches!(
        kit.assist_run("nope", "{}"),
        Err(CallError::NoSuchTool(n)) if n == "nope"
    ));
    assert!(matches!(
        kit.assist_run("wipe", "{}"),
        Err(CallError::NoSuchTool(_))
    ));
    assert!(failed(kit.assist_run("echo", "[1]")).contains("JSON object"));
    let long = format!(r#"{{"a":"{}"}}"#, "x".repeat(8192));
    assert!(failed(kit.assist_run("echo", &long)).contains("too large"));
    assert!(failed(kit.assist_run("echo", r#"{"raw":"[1]"}"#)).contains("JSON object"));
    assert!(failed(kit.assist_run("echo", r#"{"bytes":49153}"#)).contains("too large"));
    assert!(failed(kit.assist_ask("echo", "{}")).contains("network"));
    assert!(failed(kit.assist_run_approved("echo", "{}")).contains("network"));
    assert!(kit.faults().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_line_a_person_could_misread_is_refused() {
    let dir = temp("say");
    let mut kit = probe(&dir);
    let long = json!({ "say": "a".repeat(201) }).to_string();
    let why = failed(kit.assist_ask("get", &long));
    assert!(why.contains("200"), "{why}");
    for say in ["two\nlines", "turned \u{202e}round"] {
        let why = failed(kit.assist_ask("get", &json!({ "say": say }).to_string()));
        assert!(why.contains("direction"), "{why}");
    }
    let fits = json!({ "say": "a".repeat(200) }).to_string();
    assert_eq!(kit.assist_ask("get", &fits).unwrap(), "a".repeat(200));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_run_the_kit_gave_up_on_stays_restricted_until_it_ends() {
    let dir = temp("late");
    let mut kit = probe(&dir);
    kit.set_call_timeout(Duration::from_millis(100));
    assert!(matches!(
        kit.assist_run("slow", r#"{"ms":1500,"write":true}"#),
        Err(CallError::TimedOut)
    ));
    // The plugin still runs, and writes its file after the wait. The next
    // call ends after it.
    kit.set_call_timeout(Duration::from_secs(60));
    kit.assist_run("echo", "{}").unwrap();
    assert_eq!(files(&dir).len(), 1, "{:?}", files(&dir));
    // What comes after is not restricted.
    kit.assist_run_approved("get", GET).unwrap();
    assert_eq!(files(&dir).len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn saved_tracks_need_position_in_a_run_as_in_the_engine() {
    let read = |permissions: &[Permission]| {
        let dir = temp(&format!("tracks-{}", permissions.len()));
        let mut kit = plugin("assist-probe")
            .permissions(permissions)
            .data_dir(&dir)
            .start()
            .expect("assist-probe starts");
        parsed(kit.assist_run("echo", r#"{"tracks":true}"#))
    };
    let had = read(&[Permission::Position, Permission::RoutesRead]);
    assert_eq!(had["list"], "ok", "{had}");
    assert_ne!(had["read"], "NotAllowed", "{had}");
    assert_eq!(
        read(&[Permission::RoutesRead]),
        json!({ "list": "NotAllowed", "read": "NotAllowed" })
    );
}
