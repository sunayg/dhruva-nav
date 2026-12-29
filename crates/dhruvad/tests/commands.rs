// SPDX-License-Identifier: GPL-3.0-or-later

//! The command line.

mod support;

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Output, Stdio};
use std::sync::mpsc::channel;
use std::thread;

use dhruva_ai_tools::gate::{Allow, AppKey, Grants, code};
use dhruva_ai_tools::look_ups::{LookUp, add_look_up, look_ups};
use dhruva_ai_tools::vpn::VpnKey;
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use serde_json::json;
use support::*;

fn run(w: &World, args: &[&str]) -> Output {
    w.command(args).stdin(Stdio::null()).output().unwrap()
}

fn said_out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn errors(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn bad_command_lines_get_the_help_and_code_2() {
    let w = World::new();
    let long = "n".repeat(41);
    let bad: &[&[&str]] = &[
        &[],
        &["serve", "--port"],
        &["serve", "--port", "0"],
        &["serve", "--port", "65536"],
        &["serve", "--port", "1", "--port", "2"],
        &["serve", "--device"],
        &["serve", "--name", "a"],
        &["serve", "--vpn"],
        &["mcp", "--name", "a", "--device", "wg0"],
        &["mcp", "--name", "a", "--vpn"],
        &["allow", "--name", "a", "--port", "1"],
        &["mcp"],
        &["mcp", "--name"],
        &["mcp", "--name", ""],
        &["mcp", "--name="],
        &["mcp", "--name", "   "],
        &["mcp", "--name", "-x"],
        &["mcp", "--name=-x"],
        &["mcp", "--name", "--charts"],
        &["mcp", "--name", &long],
        &["mcp", "--name", "a\u{202e}b"],
        &["mcp", "--name", "a", "--name", "b"],
        &["mcp", "--name", "a", "--routes"],
        &["mcp", "--name", "a", "--charts"],
        &["mcp", "--name", "a", "--charts", "--tides"],
        &["mcp", "--name", "a", "--charts="],
        &["mcp", "--name", "a", "--what"],
        &["mcp", "--name", "a", "extra"],
        &["allow"],
        &["allow", "--name", "a", "--routes=yes"],
        &["allow", "--name", "a", "--charts", "x"],
        &["log", "--name", "a"],
        &["remove"],
        &["remove", "--name", "a", "--routes"],
        &["remove", "--name", "a", "--vpn"],
    ];
    for args in bad {
        let o = run(&w, args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(o.stdout.is_empty(), "{args:?}");
        assert!(errors(&o).contains("dhruvad mcp --name"), "{args:?}");
    }
    // Nothing was made for any of them.
    assert!(!w.own().exists());
}

#[test]
fn name_may_be_given_with_an_equals_sign() {
    let w = World::new();
    w.let_in(Allow {
        routes: false,
        position: false,
    });
    let charts = format!("--charts={}", w.charts().display());
    let name = format!("--name={NAME}");
    let mut s = Server::start(w.command(&["mcp", &name, &charts]));
    let args = json!({"route": {"points": [
        {"lat_deg": 40.0, "lon_deg": -73.95},
        {"lat_deg": 40.1, "lon_deg": -73.95},
    ]}, "speed_kn": 5.0});
    let (text, is_error) = said(&s.ask(&call(1, "route_times", args)));
    assert!(!is_error, "{text}");
}

#[test]
fn a_name_of_40_characters_is_taken() {
    let w = World::new();
    let name = "n".repeat(40);
    let o = run(&w, &["mcp", "--name", &name]);
    assert_eq!(o.status.code(), Some(0), "{}", errors(&o));
}

/// The hook that makes it panic is in debug builds only.
#[cfg(debug_assertions)]
#[test]
fn a_panic_says_one_fixed_line() {
    let w = World::new();
    let o = w
        .command(&["log"])
        .env("DHRUVAD_TEST_PANIC", "a secret 40.123")
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert_eq!(errors(&o), "dhruvad: something went wrong inside.\n");
}

#[test]
fn allow_refuses_when_dhruva_is_set_up() {
    let w = World::new();
    fs::create_dir_all(w.theirs()).unwrap();
    fs::write(w.theirs().join("dhruva.sqlite"), b"").unwrap();
    let o = run(&w, &["allow", "--name", NAME]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        errors(&o),
        "Dhruva is set up on this computer. Let the app in from Settings › Connected apps.\n"
    );
    assert!(!w.own().exists());
}

#[test]
fn allow_refuses_outside_a_terminal() {
    let w = World::new();
    let o = run(&w, &["allow", "--name", NAME]);
    assert_eq!(o.status.code(), Some(1));
    assert!(errors(&o).contains("terminal"), "{}", errors(&o));
    assert!(!w.own().exists());
}

#[test]
fn allow_refuses_when_the_usual_folder_is_set_up() {
    let w = World::new();
    fs::create_dir_all(w.theirs()).unwrap();
    fs::write(w.theirs().join("dhruva.sqlite"), b"").unwrap();
    let elsewhere = format!("--dhruva-data={}", w.tmp.path().join("new").display());
    let o = run(&w, &["allow", "--name", NAME, &elsewhere]);
    assert_eq!(o.status.code(), Some(1));
    assert!(errors(&o).starts_with("Dhruva is set up"), "{}", errors(&o));
}

/// Run `allow` in a terminal of its own, type `ahead` before the question and
/// `typed` once it is asked, and give what it showed.
fn in_a_terminal(w: &World, args: &[&str], ahead: &str, typed: &str) -> (Option<i32>, String) {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let path = ptsname(&master, Vec::new()).unwrap();
    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(rustix::fs::OFlags::NOCTTY.bits() as i32)
        .open(path.to_str().unwrap())
        .unwrap();
    let mut command = w.command(args);
    command
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave);
    let mut child = command.spawn().unwrap();
    // The command holds the terminal open too.
    drop(command);
    let mut master = File::from(master);
    let mut reader = master.try_clone().unwrap();
    master.write_all(ahead.as_bytes()).unwrap();
    let (asked, question) = channel();
    let shown = thread::spawn(move || {
        let mut all = Vec::new();
        let mut buf = [0; 1024];
        // Ends with an error when the program has gone.
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            all.extend_from_slice(&buf[..n]);
            if all.windows(3).any(|w| w == b"y/N") {
                let _ = asked.send(());
            }
        }
        String::from_utf8_lossy(&all).into_owned()
    });
    question.recv_timeout(WAIT).expect("no question");
    master.write_all(typed.as_bytes()).unwrap();
    let status = ended(&mut child, WAIT);
    (status.code(), shown.join().unwrap())
}

#[test]
fn allow_in_a_terminal_shows_the_code_and_lets_in_on_yes() {
    let w = World::new();
    let (status, shown) = in_a_terminal(&w, &["allow", "--name", NAME, "--routes"], "", "y\n");
    assert_eq!(status, Some(0), "{shown}");
    let key = AppKey::load_or_make(&w.own(), NAME).unwrap();
    assert!(shown.contains(&code(&key.sha256())), "{shown}");
    assert!(shown.contains("y/N"), "{shown}");
    let app = Grants::at(&w.own()).find(&key).unwrap();
    assert!(app.allow.routes && !app.allow.position);
}

#[test]
fn allow_lets_nobody_in_without_a_yes() {
    for typed in ["\n", "n\n", "yess\n"] {
        let w = World::new();
        let (status, shown) = in_a_terminal(&w, &["allow", "--name", NAME], "", typed);
        assert_eq!(status, Some(1), "{shown}");
        assert!(Grants::at(&w.own()).list().unwrap().is_empty());
    }
}

/// An app on another device gets a key of its own, shown once.
#[test]
fn allow_vpn_shows_a_new_key_once_and_only_after_a_yes() {
    let w = World::new();
    let args = ["allow", "--vpn", "--name", "My phone", "--position"];
    let (status, shown) = in_a_terminal(&w, &args, "", "n\n");
    assert_eq!(status, Some(1), "{shown}");
    assert!(!shown.contains("Bearer"), "{shown}");
    assert!(Grants::at(&w.own()).list().unwrap().is_empty());

    let (status, shown) = in_a_terminal(&w, &args, "", "y\n");
    assert_eq!(status, Some(0), "{shown}");
    let (_, after) = shown.split_once("Authorization: Bearer ").unwrap();
    let key = VpnKey::parse(after.trim()).expect(&shown);
    assert_eq!(shown.matches(&key.shown()).count(), 1, "{shown}");
    let app = Grants::at(&w.own()).find_vpn(&key.sha256()).unwrap();
    assert_eq!(app.name, "My phone");
    assert!(app.allow.position && !app.allow.routes);
    // Nothing of it is kept.
    assert!(!w.own().join("keys").exists());
    let o = run(&w, &["log"]);
    assert!(!said_out(&o).contains(&key.shown()), "{}", said_out(&o));
}

/// What was typed before the question was asked is no answer to it.
#[test]
fn allow_takes_no_answer_typed_ahead() {
    let w = World::new();
    let (status, shown) = in_a_terminal(&w, &["allow", "--name", NAME], "y\n", "n\n");
    assert_eq!(status, Some(1), "{shown}");
    assert!(Grants::at(&w.own()).list().unwrap().is_empty());
}

#[test]
fn log_prints_last_look_ups() {
    let w = World::new();
    let o = run(&w, &["log"]);
    assert!(o.status.success());
    assert_eq!(said_out(&o), "No app is let in.\n");

    w.let_in(Allow {
        routes: false,
        position: false,
    });
    let mut s = w.server();
    s.ask(&call(1, "routes", json!({})));
    let args = json!({"point": {"lat_deg": 91.0, "lon_deg": 0.0}});
    s.ask(&call(2, "chart_at", args));
    let o = run(&w, &["log"]);
    assert!(o.status.success());
    assert!(o.stderr.is_empty(), "{}", errors(&o));
    let text = said_out(&o);
    assert!(text.starts_with(NAME), "{text}");
    let lines: Vec<&str> = text.lines().skip(1).collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].ends_with("chart_at"), "{text}");
    assert!(lines[1].ends_with("routes (not allowed)"), "{text}");

    // Dhruva's list counts once there is a data file.
    fs::create_dir_all(w.theirs()).unwrap();
    fs::write(w.theirs().join("dhruva.sqlite"), b"").unwrap();
    assert_eq!(said_out(&run(&w, &["log"])), "No app is let in.\n");
    fs::write(w.theirs().join("connected_apps.json"), b"{not a list").unwrap();
    let o = run(&w, &["log"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        errors(&o),
        "The list of connected apps is damaged: nobody is let in.\n"
    );
}

#[test]
fn allow_vpn_is_refused_where_dhruva_is_set_up() {
    let w = World::new();
    fs::create_dir_all(w.theirs()).unwrap();
    fs::write(w.theirs().join("dhruva.sqlite"), b"").unwrap();
    let o = run(&w, &["allow", "--vpn", "--name", NAME]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        errors(&o),
        "Dhruva is set up on this computer. Let the app in from Settings › Connected apps.\n"
    );
    assert_eq!(said_out(&o), "");
    assert!(!w.own().join("connected_apps.json").exists());
}

#[test]
fn remove_takes_away_one_app_by_its_name() {
    let w = World::new();
    let off = Allow {
        routes: false,
        position: false,
    };
    w.let_in(off);
    let old_key = AppKey::load_or_make(&w.own(), NAME).unwrap().sha256();
    let app = Grants::at(&w.own()).list().unwrap()[0].id;
    let look_up = LookUp {
        at: chrono::Utc::now(),
        tool: "my_drafts".into(),
        allowed: true,
    };
    add_look_up(&w.own(), app, look_up).unwrap();
    // The same name on another device goes too, another name stays.
    let grants = Grants::at(&w.own());
    for name in [NAME, "Other app"] {
        let key = VpnKey::make().unwrap();
        grants.add_vpn(name, &key.sha256(), off).unwrap();
    }
    let o = run(&w, &["remove", "--name", NAME]);
    assert!(o.status.success(), "{}", errors(&o));
    assert_eq!(said_out(&o), "Removed.\n");
    let left: Vec<String> = grants.list().unwrap().into_iter().map(|a| a.name).collect();
    assert_eq!(left, ["Other app"]);
    assert_eq!(look_ups(&w.own(), app), []);
    // Its saved key is gone too: a new yes starts with a new key.
    let new_key = AppKey::load_or_make(&w.own(), NAME).unwrap().sha256();
    assert_ne!(new_key, old_key);

    let o = run(&w, &["remove", "--name", NAME]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(errors(&o), "No app of that name is let in.\n");
}

#[test]
fn remove_is_refused_where_dhruva_is_set_up() {
    let w = World::new();
    w.let_in(Allow {
        routes: false,
        position: false,
    });
    fs::create_dir_all(w.theirs()).unwrap();
    fs::write(w.theirs().join("dhruva.sqlite"), b"").unwrap();
    let o = run(&w, &["remove", "--name", NAME]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        errors(&o),
        "Dhruva is set up on this computer. Remove the app in Settings › Connected apps.\n"
    );
    assert_eq!(Grants::at(&w.own()).list().unwrap().len(), 1);
}

#[test]
fn help_is_printed_on_standard_output() {
    let w = World::new();
    for args in [["--help"], ["-h"], ["help"]] {
        let o = run(&w, &args);
        assert!(o.status.success(), "{args:?}");
        assert!(said_out(&o).contains("dhruvad mcp --name"), "{args:?}");
        assert!(o.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn allow_and_log_take_the_folder_of_dhruva() {
    let w = World::new();
    let elsewhere = w.tmp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("dhruva.sqlite"), b"").unwrap();
    let elsewhere = elsewhere.to_str().unwrap();
    let args = ["allow", "--name", NAME, "--dhruva-data", elsewhere];
    let o = run(&w, &args);
    assert_eq!(o.status.code(), Some(1));
    assert!(errors(&o).starts_with("Dhruva is set up"), "{}", errors(&o));

    w.let_in(Allow {
        routes: false,
        position: false,
    });
    assert!(said_out(&run(&w, &["log"])).starts_with(NAME));
    // That folder's list counts, and it is empty.
    let o = run(&w, &["log", &format!("--dhruva-data={elsewhere}")]);
    assert_eq!(said_out(&o), "No app is let in.\n", "{}", errors(&o));
}
