// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The messages of the tools a plugin offers to AI apps.

use dhruva_plugin_protocol::*;
use std::io::Cursor;

fn tool(name: &str) -> AssistTool {
    AssistTool {
        name: name.into(),
        description: "d".into(),
        input_schema: r#"{"type":"object"}"#.into(),
        is_job: false,
        uses_network: false,
    }
}

fn loaded(tools: Vec<AssistTool>) -> FromHost {
    FromHost::Loaded {
        plugin: PluginId("p".into()),
        offers: Offers {
            layers: vec![],
            panels: vec![],
            commands: vec![],
            settings_schema: None,
            wants: vec![],
        },
        compiled: None,
        tools,
    }
}

fn call(call: Call) -> ToHost {
    ToHost::Call {
        id: CallId(1),
        plugin: PluginId("p".into()),
        call,
    }
}

fn ask(name: String, args: String) -> ToHost {
    call(Call::AssistAsk { name, args })
}

fn run(name: String, args: String) -> ToHost {
    call(Call::Assist {
        job: 1,
        name,
        args,
        is_job: true,
    })
}

fn decodes<M: serde::Serialize + serde::de::DeserializeOwned>(m: &M) -> bool {
    let mut buf = Vec::new();
    write_frame(&mut buf, m).unwrap();
    read_frame::<_, M>(&mut Cursor::new(buf)).is_ok()
}

#[test]
fn assist_messages_are_bounded_while_decoding() {
    let n = |len: usize| "a".repeat(len);
    let tools = |count: usize| (0..count).map(|i| tool(&format!("t{i}"))).collect();
    assert!(decodes(&loaded(tools(MAX_ASSIST_TOOLS))));
    assert!(!decodes(&loaded(tools(MAX_ASSIST_TOOLS + 1))));

    let with = |f: &dyn Fn(&mut AssistTool)| {
        let mut t = tool("a");
        f(&mut t);
        loaded(vec![t])
    };
    assert!(decodes(&with(&|t| t.name = n(MAX_ASSIST_NAME_BYTES))));
    assert!(!decodes(&with(&|t| t.name = n(MAX_ASSIST_NAME_BYTES + 1))));
    // 1,000 characters of 4 bytes each fit; more bytes than that do not.
    assert!(decodes(&with(
        &|t| t.description = "🌊".repeat(MAX_ASSIST_DESCRIPTION_CHARS)
    )));
    assert!(!decodes(&with(
        &|t| t.description = n(4 * MAX_ASSIST_DESCRIPTION_CHARS + 1)
    )));
    assert!(decodes(&with(
        &|t| t.input_schema = n(MAX_ASSIST_SCHEMA_BYTES)
    )));
    assert!(!decodes(&with(
        &|t| t.input_schema = n(MAX_ASSIST_SCHEMA_BYTES + 1)
    )));

    for make in [ask, run] {
        assert!(decodes(&make(
            n(MAX_ASSIST_NAME_BYTES),
            n(MAX_ASSIST_ARGS_BYTES)
        )));
        assert!(!decodes(&make(n(MAX_ASSIST_NAME_BYTES + 1), n(1))));
        assert!(!decodes(&make(n(1), n(MAX_ASSIST_ARGS_BYTES + 1))));
    }
}

#[test]
fn a_tool_list_is_checked() {
    let ok = |t: &[AssistTool]| check_assist_tools(t);
    assert_eq!(ok(&[]), Ok(()));
    assert_eq!(ok(&[tool("a_1"), tool(&"z".repeat(64))]), Ok(()));
    let many: Vec<_> = (0..17).map(|i| tool(&format!("t{i}"))).collect();
    assert!(ok(&many[..16]).is_ok());
    assert!(ok(&many).unwrap_err().contains("16"));
    assert!(ok(&[tool("a"), tool("a")]).unwrap_err().contains("twice"));
    let long = "a".repeat(65);
    for name in ["", "A", "a-b", "a b", "é", long.as_str()] {
        assert!(ok(&[tool(name)]).is_err(), "{name:?}");
    }
    let mut t = tool("a");
    t.description = "é".repeat(MAX_ASSIST_DESCRIPTION_CHARS);
    assert!(ok(std::slice::from_ref(&t)).is_ok());
    t.description.push('é');
    assert!(ok(&[t]).unwrap_err().contains("description"));
    for schema in ["[]", "1", "{", "", "\"x\""] {
        let mut t = tool("a");
        t.input_schema = schema.into();
        assert!(ok(&[t]).unwrap_err().contains("schema"), "{schema:?}");
    }
    let mut t = tool("a");
    t.input_schema = format!("{{\"a\":\"{}\"}}", "x".repeat(8192));
    assert!(ok(&[t]).unwrap_err().contains("schema"));
}

#[test]
fn the_limits_of_a_tool_list() {
    assert_eq!(
        (
            MAX_ASSIST_TOOLS,
            MAX_ASSIST_DESCRIPTION_CHARS,
            MAX_ASSIST_SCHEMA_BYTES
        ),
        (16, 300, 2048)
    );
}

#[test]
fn a_line_to_ask_a_person_is_refused_never_cut() {
    assert_eq!(MAX_ASK_LINE_CHARS, 200);
    assert_eq!(check_ask_line(&"é".repeat(200)), Ok(()));
    let long = check_ask_line(&"é".repeat(201)).unwrap_err();
    assert!(long.contains("200"), "{long}");
    for c in [
        '\n', '\r', '\t', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}', '\u{61c}',
        '\u{200e}', '\u{200f}', '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}',
    ] {
        assert!(check_ask_line(&format!("a{c}b")).is_err(), "{c:?}");
    }
    // A person is never asked to say yes to nothing.
    for blank in ["", " ", "   \u{a0}\u{3000}"] {
        assert!(check_ask_line(blank).is_err(), "{blank:?}");
    }
}
