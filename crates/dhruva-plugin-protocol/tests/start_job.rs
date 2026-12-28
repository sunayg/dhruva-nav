// SPDX-License-Identifier: Apache-2.0 OR MIT
//! `jobs.start` on the wire (protocol 7) and the argument rules.

use dhruva_plugin_protocol::*;
use std::io::Cursor;

fn round_trip<M: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
    m: M,
) {
    let mut buf = Vec::new();
    write_frame(&mut buf, &m).expect("write");
    let back: M = read_frame(&mut Cursor::new(buf)).expect("read");
    assert_eq!(back, m);
}

fn at(lat_deg: f64, lon_deg: f64) -> Value {
    Value::Position(LatLon { lat_deg, lon_deg })
}

#[test]
fn start_job_messages_round_trip() {
    round_trip(Request::StartJob {
        name: "compute".into(),
        args: vec![("steps".into(), Value::Int(3)), ("to".into(), at(1.0, 2.0))],
    });
    round_trip(Reply::JobStarted { job: 42 });
    const { assert!(PROTOCOL_VERSION >= 7) };
}

#[test]
fn too_many_arguments_do_not_decode() {
    let args = (0..=MAX_ARGS)
        .map(|i| (format!("a{i}"), Value::Int(1)))
        .collect();
    let mut buf = Vec::new();
    write_frame(
        &mut buf,
        &Request::StartJob {
            name: "x".into(),
            args,
        },
    )
    .unwrap();
    assert!(read_frame::<_, Request>(&mut Cursor::new(buf)).is_err());
}

#[test]
fn job_arguments_are_checked_against_what_the_command_takes() {
    let ok = |a: Vec<(String, Value)>, takes| check_job_args(&a, takes).is_ok();
    assert!(ok(vec![], false));
    assert!(ok(vec![("n".into(), Value::Int(1))], false));
    assert!(ok(vec![("to".into(), at(1.0, 2.0))], true));
    assert!(!ok(vec![], true), "a position is needed");
    assert!(
        !ok(vec![("to".into(), at(1.0, 2.0))], false),
        "none is taken"
    );
    assert!(
        !ok(vec![("to".into(), at(95.0, 2.0))], true),
        "off the globe"
    );
    assert!(!ok(vec![("x".into(), Value::Float(f64::NAN))], false));
    assert!(!ok(
        vec![("x".into(), Value::Int(1)), ("x".into(), Value::Int(2))],
        false
    ));
    assert!(!ok(vec![("".into(), Value::Int(1))], false));
}
