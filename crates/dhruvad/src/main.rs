// SPDX-License-Identifier: GPL-3.0-or-later

//! `dhruvad`: Dhruva's MCP server, and two small commands beside it.
//!
//! With `mcp`, standard output carries only MCP, and standard error only this
//! program's own fixed lines: what the engine writes there goes nowhere. So
//! too with `serve`. The other commands talk to a person on standard output.
//! Never a key, but for the new one `allow --vpn` shows once.

mod cli;

use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rustix::termios::QueueSelector;

use dhruva_ai_tools::desk::DeskConfig;
use dhruva_ai_tools::gate::{Allow, AppKey, Grants, code, dhruva_data_dir, own_dir};
use dhruva_ai_tools::look_ups::look_ups;
use dhruva_ai_tools::look_ups::remove_look_ups;
use dhruva_ai_tools::reader::ReaderConfig;
use dhruva_ai_tools::vpn::VpnKey;
use dhruvad::out::{hush, say, tell};
use dhruvad::serve::{ServeConfig, set_up};
use dhruvad::{mcp, serve};

use cli::Command;

const SET_UP: &str =
    "Dhruva is set up on this computer. Let the app in from Settings › Connected apps.";
const SET_UP_REMOVE: &str =
    "Dhruva is set up on this computer. Remove the app in Settings › Connected apps.";
const NO_HOME: &str = "No home folder: set HOME.";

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
        } => over_stdio(name, charts, tides, dhruva_data),
        Command::Serve {
            device,
            port,
            charts,
            tides,
            dhruva_data,
        } => return over_vpn(device, port, charts, tides, dhruva_data),
        Command::Allow {
            name,
            allow,
            vpn,
            dhruva_data,
        } => let_in(&name, allow, vpn, dhruva_data),
        Command::Remove { name, dhruva_data } => remove(&name, dhruva_data),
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

/// The server's folder and Dhruva's, and what to read.
fn config(
    name: Option<String>,
    charts: Vec<PathBuf>,
    tides: Vec<PathBuf>,
    dhruva_data: Option<PathBuf>,
) -> Result<DeskConfig, String> {
    let own = own_dir().ok_or(NO_HOME)?;
    let dhruva_data = dhruva_data.or_else(dhruva_data_dir).ok_or(NO_HOME)?;
    Ok(DeskConfig {
        name,
        reader: ReaderConfig {
            own_dir: own,
            dhruva_data: Some(dhruva_data.clone()),
            charts,
            tides: tide_files(tides),
            plugin_host: std::env::current_exe()
                .ok()
                .and_then(|exe| host_beside(&exe)),
        },
        dhruva_data,
    })
}

/// The plugin host is installed beside this program, both in `lib/`.
fn host_beside(exe: &Path) -> Option<PathBuf> {
    Some(exe.parent()?.join("dhruva-plugin-host"))
}

/// Have Linux stop this program before Dhruva when memory runs out. A failure
/// changes nothing that matters.
fn give_way_on_memory() {
    const SCORE: i32 = 500;
    let path = "/proc/self/oom_score_adj";
    let lower = fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .is_some_and(|now| now < SCORE);
    if lower {
        let _ = fs::write(path, SCORE.to_string());
    }
}

/// Dhruva comes first, and standard error is kept for our own lines. Before
/// any thread is started: they inherit this.
fn quietly() -> Result<(), String> {
    give_way_on_memory();
    // It fails only if the process is lower already.
    let _ = rustix::process::setpriority_process(None, 10);
    hush().map_err(|e| format!("Dhruva's MCP server can't start: {e}"))
}

fn over_stdio(
    name: String,
    charts: Vec<PathBuf>,
    tides: Vec<PathBuf>,
    dhruva_data: Option<PathBuf>,
) -> Result<(), String> {
    quietly()?;
    mcp::serve(config(Some(name), charts, tides, dhruva_data)?)
}

fn over_vpn(
    device: Option<String>,
    port: u16,
    charts: Vec<PathBuf>,
    tides: Vec<PathBuf>,
    dhruva_data: Option<PathBuf>,
) -> ExitCode {
    // A session of its own: it goes on when whatever started it goes. This
    // fails only for the leader of a terminal's job, which stays there.
    let _ = rustix::process::setsid();
    let ready = quietly()
        .and_then(|()| config(None, charts, tides, dhruva_data))
        .and_then(|desk| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("Dhruva's MCP server can't start: {e}"))?;
            Ok((desk, runtime))
        });
    let (desk, runtime) = match ready {
        Ok(ready) => ready,
        Err(why) => {
            tell(&why);
            return ExitCode::FAILURE;
        }
    };
    let cfg = ServeConfig {
        desk,
        usual: dhruva_data_dir(),
        device,
        port,
    };
    let done = runtime.block_on(serve::run(cfg));
    // A call still at work is not waited for.
    runtime.shutdown_background();
    done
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

/// `dhruvad allow`: let an app in on a computer without Dhruva.
fn let_in(name: &str, allow: Allow, vpn: bool, dhruva_data: Option<PathBuf>) -> Result<(), String> {
    without_dhruva(dhruva_data, SET_UP)?;
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err("Run this in a terminal: a person has to answer.".into());
    }
    let own = own_dir().ok_or(NO_HOME)?;
    // For another device: a new key, typed in there by the person.
    let (hash, theirs) = if vpn {
        let key = VpnKey::make().map_err(|e| e.to_string())?;
        (key.sha256(), Some(key))
    } else {
        let key = AppKey::load_or_make(&own, name).map_err(|e| e.to_string())?;
        (key.sha256(), None)
    };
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
    let may = may.join(", ");
    let _ = match &theirs {
        Some(_) => write!(
            out,
            "\"{name}\" on another device may {may}. Let it in? [y/N] "
        ),
        None => write!(
            out,
            "\"{name}\" asks to {may}.\nIts code is {}. Let it in? [y/N] ",
            code(&hash)
        ),
    };
    let _ = out.flush();
    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
        return Err("Not let in.".into());
    }
    let grants = Grants::at(&own);
    match &theirs {
        Some(_) => grants.add_vpn(name, &hash, allow),
        None => grants.add(name, &hash, allow),
    }
    .map_err(|e| e.to_string())?;
    say("Let in.");
    if let Some(key) = theirs {
        say(&format!(
            "Its key is shown only now. In the app, set the header\n\
             Authorization: Bearer {}",
            key.shown()
        ));
    }
    Ok(())
}

/// Refuse with `why` where Dhruva is set up: the list is Dhruva's there.
fn without_dhruva(dhruva_data: Option<PathBuf>, why: &str) -> Result<(), String> {
    // The usual folder counts also when another one is named.
    let usual = dhruva_data_dir();
    if dhruva_data.is_none() && usual.is_none() {
        return Err(NO_HOME.into());
    }
    if [usual, dhruva_data].iter().flatten().any(|f| set_up(f)) {
        return Err(why.into());
    }
    Ok(())
}

/// `dhruvad remove`: every app of that name, on this computer and on others.
fn remove(name: &str, dhruva_data: Option<PathBuf>) -> Result<(), String> {
    without_dhruva(dhruva_data, SET_UP_REMOVE)?;
    let own = own_dir().ok_or(NO_HOME)?;
    let grants = Grants::at(&own);
    let apps = grants.list().map_err(|e| e.to_string())?;
    let named: Vec<_> = apps.iter().filter(|a| a.name == name).collect();
    if named.is_empty() {
        return Err("No app of that name is let in.".into());
    }
    for app in named {
        grants.remove(app.id).map_err(|e| e.to_string())?;
        // Its saved key would otherwise work again after a new yes.
        AppKey::forget(&own, &app.name, &app.key_sha256).map_err(|e| e.to_string())?;
        remove_look_ups(&own, app.id).map_err(|e| e.to_string())?;
    }
    say("Removed.");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_host_is_the_one_beside_this_program() {
        assert_eq!(
            host_beside(Path::new("/opt/dhruva/lib/dhruvad")),
            Some(PathBuf::from("/opt/dhruva/lib/dhruva-plugin-host"))
        );
    }
}
