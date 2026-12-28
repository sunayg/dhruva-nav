// SPDX-License-Identifier: GPL-3.0-or-later

//! What the program says, on standard output and standard error. Never a key.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::sync::OnceLock;

/// Standard error as it was, once [`hush`] has pointed it elsewhere.
static STDERR: OnceLock<File> = OnceLock::new();

/// A line on standard error. Never fails: there may be nobody to read it.
pub fn tell(line: &str) {
    let _ = match STDERR.get() {
        Some(mut kept) => writeln!(kept, "{line}"),
        None => writeln!(io::stderr(), "{line}"),
    };
}

/// A line on standard output, for a person. Never fails.
pub fn say(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

/// Keep standard error for [`tell`] and send everything else written there
/// nowhere: the engine's lines can hold file paths, and an AI app keeps them
/// in its log.
pub fn hush() -> io::Result<()> {
    let kept = File::from(rustix::io::dup(io::stderr())?);
    let nowhere = OpenOptions::new().write(true).open("/dev/null")?;
    let _ = STDERR.set(kept);
    rustix::stdio::dup2_stderr(nowhere)?;
    Ok(())
}
