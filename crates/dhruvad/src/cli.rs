// SPDX-License-Identifier: GPL-3.0-or-later

//! The command line, read by hand: three commands and their options.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use dhruva_ai_tools::gate::{Allow, clean_name};

pub const HELP: &str = "\
Dhruva's MCP server.

  dhruvad mcp --name \"My AI app\" [--charts DIR]... [--tides DIR]... [--dhruva-data DIR]
      What an AI app starts. Give each AI app its own name.
  dhruvad allow --name \"My AI app\" [--routes] [--position] [--dhruva-data DIR]
      Let an app in on a computer without Dhruva.
  dhruvad log [--dhruva-data DIR]
      What each app looked up.";

#[derive(Debug, PartialEq)]
pub enum Command {
    Help,
    Mcp {
        name: String,
        charts: Vec<PathBuf>,
        tides: Vec<PathBuf>,
        dhruva_data: Option<PathBuf>,
    },
    Allow {
        name: String,
        allow: Allow,
        dhruva_data: Option<PathBuf>,
    },
    Log {
        dhruva_data: Option<PathBuf>,
    },
}

/// The value of an option: after its `=`, or the next argument, which then
/// must not look like an option.
fn value(
    option: &str,
    inline: Option<OsString>,
    args: &mut impl Iterator<Item = OsString>,
) -> Result<OsString, String> {
    let value = match inline {
        Some(v) => v,
        None => args
            .next()
            .filter(|v| !v.as_bytes().starts_with(b"-"))
            .ok_or_else(|| format!("{option} needs a value."))?,
    };
    if value.is_empty() {
        return Err(format!("{option} needs a value."));
    }
    Ok(value)
}

/// A name that is shown to the person as it was typed. A longer one, or one
/// with characters that don't show, would be shown as another name.
fn name(value: OsString) -> Result<String, String> {
    let bad = || "--name needs 1 to 40 plain characters, not starting with \"-\".".to_string();
    let name = value.into_string().map_err(|_| bad())?;
    let name = name.trim();
    if name.starts_with('-') || clean_name(name) != name {
        return Err(bad());
    }
    Ok(name.to_string())
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut args = args.into_iter();
    let command = args.next().unwrap_or_default();
    let command = command.to_str().unwrap_or_default();
    if matches!(command, "--help" | "-h" | "help") {
        return Ok(Command::Help);
    }
    if !matches!(command, "mcp" | "allow" | "log") {
        return Err("Give a command: mcp, allow or log.".into());
    }
    let (mut named, mut data) = (None, None);
    let (mut charts, mut tides) = (Vec::new(), Vec::new());
    let mut allow = Allow {
        routes: false,
        position: false,
    };
    while let Some(arg) = args.next() {
        let bytes = arg.into_vec();
        let (option, inline) = match bytes.iter().position(|b| *b == b'=') {
            Some(at) => (
                &bytes[..at],
                Some(OsString::from_vec(bytes[at + 1..].to_vec())),
            ),
            None => (&bytes[..], None),
        };
        let option = String::from_utf8_lossy(option).into_owned();
        let unknown = || format!("Unknown option for {command}.");
        match (command, option.as_str()) {
            ("mcp" | "allow", "--name") if named.is_none() => {
                named = Some(name(value(&option, inline, &mut args)?)?);
            }
            ("mcp", "--charts") => charts.push(value(&option, inline, &mut args)?.into()),
            ("mcp", "--tides") => tides.push(value(&option, inline, &mut args)?.into()),
            (_, "--dhruva-data") if data.is_none() => {
                data = Some(value(&option, inline, &mut args)?.into());
            }
            ("allow", "--routes") if inline.is_none() => allow.routes = true,
            ("allow", "--position") if inline.is_none() => allow.position = true,
            _ => return Err(unknown()),
        }
    }
    let needed = || format!("{command} needs --name.");
    Ok(match command {
        "mcp" => Command::Mcp {
            name: named.ok_or_else(needed)?,
            charts,
            tides,
            dhruva_data: data,
        },
        "allow" => Command::Allow {
            name: named.ok_or_else(needed)?,
            allow,
            dhruva_data: data,
        },
        _ => Command::Log { dhruva_data: data },
    })
}
