// SPDX-License-Identifier: GPL-3.0-or-later

//! `dhruvad`: Dhruva's MCP server, and two small commands beside it.
//!
//! With `mcp`, standard output carries only MCP, and standard error only this
//! program's own fixed lines: what the engine writes there goes nowhere. The
//! other commands talk to a person on standard output. Never a key.

mod cli;
// Until `serve` uses it.
#[cfg_attr(not(test), expect(dead_code))]
mod guard;
mod mcp;
// Until `serve` uses it.
#[cfg_attr(not(test), expect(dead_code))]
mod net;
mod pace;

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::OnceLock;

use rustix::termios::QueueSelector;

use dhruva_ai_tools::desk::DeskConfig;
use dhruva_ai_tools::gate::{Allow, AppKey, Grants, code, dhruva_data_dir, own_dir};
use dhruva_ai_tools::look_ups::look_ups;
use dhruva_ai_tools::reader::ReaderConfig;

use cli::Command;

/// The engine's name for Dhruva's data file.
const DATA_FILE: &str = "dhruva.sqlite";
const SET_UP: &str =
    "Dhruva is set up on this computer. Let the app in from Settings › Connected apps.";
const NO_HOME: &str = "No home folder: set HOME.";

/// Standard error as it was, once [`hush`] has pointed it elsewhere.
static STDERR: OnceLock<File> = OnceLock::new();

/// A line on standard error. Never fails: there may be nobody to read it.
fn tell(line: &str) {
    let _ = match STDERR.get() {
        Some(mut kept) => writeln!(kept, "{line}"),
        None => writeln!(io::stderr(), "{line}"),
    };
}

/// A line on standard output, for a person. Never fails.
fn say(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

/// Keep standard error for [`tell`] and send everything else written there
/// nowhere: the engine's lines can hold file paths, and an AI app keeps them
/// in its log.
fn hush() -> io::Result<()> {
    let kept = File::from(rustix::io::dup(io::stderr())?);
    let nowhere = OpenOptions::new().write(true).open("/dev/null")?;
    let _ = STDERR.set(kept);
    rustix::stdio::dup2_stderr(nowhere)?;
    Ok(())
}

fn main() -> ExitCode {
    // A panic's message could hold a position, a name or a path.
    std::panic::set_hook(Box::new(|_| tell("dhruvad: something went wrong inside.")));
    #[cfg(debug_assertions)]
    if let Ok(what) = std::env::var("DHRUVAD_TEST_PANIC") {
        panic!("{what}");
    }

    let command = match cli::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(why) => {
            tell(&format!("{why}\n{}", cli::HELP));
            return ExitCode::from(2);
        }
    };
    let done = match command {
        Command::Help => {
            say(cli::HELP);
            Ok(())
        }
        Command::Mcp {
            name,
            charts,
            tides,
            dhruva_data,
        } => serve(name, charts, tides, dhruva_data),
        Command::Allow {
            name,
            allow,
            dhruva_data,
        } => let_in(&name, allow, dhruva_data),
        Command::Log { dhruva_data } => log(dhruva_data),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            tell(&why);
            ExitCode::FAILURE
        }
    }
}

fn serve(
    name: String,
    charts: Vec<PathBuf>,
    tides: Vec<PathBuf>,
    dhruva_data: Option<PathBuf>,
) -> Result<(), String> {
    // Dhruva comes first. Before any thread is started: they inherit this.
    // It fails only if the process is lower already.
    let _ = rustix::process::setpriority_process(None, 10);
    hush().map_err(|e| format!("Dhruva's MCP server can't start: {e}"))?;
    let own = own_dir().ok_or(NO_HOME)?;
    let dhruva_data = dhruva_data.or_else(dhruva_data_dir).ok_or(NO_HOME)?;
    mcp::serve(DeskConfig {
        name: Some(name),
        reader: ReaderConfig {
            own_dir: own,
            dhruva_data: Some(dhruva_data.clone()),
            charts,
            tides: tide_files(tides),
        },
        dhruva_data,
    })
}

/// The tide files of what `--tides` named: the TCD and IDX files of a folder
/// (an IDX brings its HARMONIC file). A folder with none, or one that can't
/// be read, stays as it is, and answers then name it as missing.
fn tide_files(named: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for path in named {
        let mut inside: Vec<PathBuf> = fs::read_dir(&path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension().is_some_and(|e| {
                        e.eq_ignore_ascii_case("tcd") || e.eq_ignore_ascii_case("idx")
                    })
            })
            .collect();
        inside.sort();
        if inside.is_empty() {
            all.push(path);
        } else {
            all.append(&mut inside);
        }
    }
    all
}

/// Whether Dhruva has a data file in `folder`. When that can't be told, it
/// counts as there, as at the gate.
fn set_up(folder: &Path) -> bool {
    !matches!(fs::symlink_metadata(folder.join(DATA_FILE)),
        Err(e) if e.kind() == io::ErrorKind::NotFound)
}

/// `dhruvad allow`: let an app in on a computer without Dhruva.
fn let_in(name: &str, allow: Allow, dhruva_data: Option<PathBuf>) -> Result<(), String> {
    // The usual folder counts also when another one is named.
    let usual = dhruva_data_dir();
    if dhruva_data.is_none() && usual.is_none() {
        return Err(NO_HOME.into());
    }
    if [usual, dhruva_data].iter().flatten().any(|f| set_up(f)) {
        return Err(SET_UP.into());
    }
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err("Run this in a terminal: a person has to answer.".into());
    }
    let own = own_dir().ok_or(NO_HOME)?;
    let key = AppKey::load_or_make(&own, name).map_err(|e| e.to_string())?;
    let hash = key.sha256();
    let mut may = vec!["read charts and tides"];
    if allow.routes {
        may.push("read saved routes and marks");
    }
    if allow.position {
        may.push("read saved tracks");
    }
    // Nothing typed before the question answers it.
    rustix::termios::tcflush(io::stdin(), QueueSelector::IFlush).map_err(|e| e.to_string())?;
    let mut out = io::stdout();
    let _ = write!(
        out,
        "\"{name}\" asks to {}.\nIts code is {}. Let it in? [y/N] ",
        may.join(", "),
        code(&hash)
    );
    let _ = out.flush();
    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
        return Err("Not let in.".into());
    }
    Grants::at(&own)
        .add(name, &hash, allow)
        .map_err(|e| e.to_string())?;
    say("Let in.");
    Ok(())
}

/// `dhruvad log`: who is let in, and what each looked up.
fn log(dhruva_data: Option<PathBuf>) -> Result<(), String> {
    let own = own_dir().ok_or(NO_HOME)?;
    let theirs = dhruva_data.or_else(dhruva_data_dir).ok_or(NO_HOME)?;
    let list = if set_up(&theirs) { &theirs } else { &own };
    let apps = Grants::at(list)
        .list()
        .map_err(|_| "The list of connected apps is damaged: nobody is let in.")?;
    if apps.is_empty() {
        say("No app is let in.");
    }
    // What is in a file goes to a terminal: no control characters.
    let shown = |text: &str| text.replace(char::is_control, " ");
    for app in apps {
        let yes = |b| if b { "yes" } else { "no" };
        say(&format!(
            "{} (routes: {}, position: {})",
            shown(&app.name),
            yes(app.allow.routes),
            yes(app.allow.position)
        ));
        for l in look_ups(&own, app.id) {
            let refused = if l.allowed { "" } else { " (not allowed)" };
            say(&format!(
                "  {}  {}{refused}",
                l.at.format("%Y-%m-%d %H:%M:%S UTC"),
                shown(&l.tool)
            ));
        }
    }
    Ok(())
}
