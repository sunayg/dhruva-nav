// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The tools a plugin offers to AI apps (the optional, unstable export
//! `assistant-guest`), and their limits.

use crate::bounds::bytes_str;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Most tools of one plugin.
pub const MAX_ASSIST_TOOLS: usize = 16;
/// Longest name of a tool, in bytes.
pub const MAX_ASSIST_NAME_BYTES: usize = 64;
/// Longest description of a tool, in chars.
pub const MAX_ASSIST_DESCRIPTION_CHARS: usize = 1000;
/// Longest schema of a tool's arguments, in bytes.
pub const MAX_ASSIST_SCHEMA_BYTES: usize = 8 * 1024;
/// Longest arguments of one call (the AI's question), in bytes.
pub const MAX_ASSIST_ARGS_BYTES: usize = 8 * 1024;
/// Longest answer of a tool, in bytes.
pub const MAX_ASSIST_ANSWER_BYTES: usize = 48 * 1024;

/// One tool, as the plugin lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistTool {
    #[serde(deserialize_with = "bytes_str::<_, MAX_ASSIST_NAME_BYTES>")]
    pub name: String,
    /// Bounded in bytes here (4 for each char); [`check_assist_tools`]
    /// counts the chars.
    #[serde(deserialize_with = "bytes_str::<_, { 4 * MAX_ASSIST_DESCRIPTION_CHARS }>")]
    pub description: String,
    /// JSON Schema of the arguments, an object.
    #[serde(deserialize_with = "bytes_str::<_, MAX_ASSIST_SCHEMA_BYTES>")]
    pub input_schema: String,
    pub is_job: bool,
    pub uses_network: bool,
}

/// The rules of a plugin's tool list. The error says why, in words for the
/// plugin's log. A list that breaks one gives the plugin no tools at all.
pub fn check_assist_tools(tools: &[AssistTool]) -> Result<(), String> {
    if tools.len() > MAX_ASSIST_TOOLS {
        return Err(format!("at most {MAX_ASSIST_TOOLS} tools"));
    }
    let mut names = HashSet::new();
    for (i, t) in tools.iter().enumerate() {
        let ok_name = !t.name.is_empty()
            && t.name.len() <= MAX_ASSIST_NAME_BYTES
            && t.name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_');
        if !ok_name {
            return Err(format!(
                "the name of tool {} is not 1 to {MAX_ASSIST_NAME_BYTES} of a-z, 0-9 and _",
                i + 1
            ));
        }
        if !names.insert(t.name.as_str()) {
            return Err(format!("the name {} is used twice", t.name));
        }
        if t.description.chars().count() > MAX_ASSIST_DESCRIPTION_CHARS {
            return Err(format!(
                "{}: the description is over {MAX_ASSIST_DESCRIPTION_CHARS} characters",
                t.name
            ));
        }
        let object = t.input_schema.len() <= MAX_ASSIST_SCHEMA_BYTES
            && serde_json::from_str::<serde_json::Value>(&t.input_schema)
                .is_ok_and(|v| v.is_object());
        if !object {
            return Err(format!(
                "{}: the input schema is not a JSON object of at most {MAX_ASSIST_SCHEMA_BYTES} bytes",
                t.name
            ));
        }
    }
    Ok(())
}
