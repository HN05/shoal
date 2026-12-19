use std::{
    ffi::OsStr,
    os::unix::process::CommandExt as _,
    process::{Command, ExitStatus, Stdio},
};

use anyhow::{Context as _, Result, bail};
use quay_core::effects::TerminalTarget;

/// Hand `url` to the desktop's opener, which is not waited for: it may run
/// the application itself until that closes. It runs in a process group of
/// its own, so it outlives the terminal's hangup.
pub fn open(url: &str) -> Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(opener)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .with_context(|| format!("Could not run {opener} to open {url}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Show `target` on this terminal, which the caller has given back, until
/// the user detaches from it or it ends.
pub fn show(target: &TerminalTarget) -> Result<()> {
    let arguments = showing(target);
    let status = Command::new(SHOAL)
        .args(&arguments)
        .status()
        .with_context(|| format!("Could not run {}", printed(&arguments)))?;
    ended(status, &arguments)
}

const SHOAL: &str = "shoal";

/// The arguments of the Shoal command that shows `target` on a terminal.
fn showing(target: &TerminalTarget) -> Vec<String> {
    match target {
        TerminalTarget::Agent { space } => vec!["attach".to_owned(), space.to_string()],
        TerminalTarget::Demo { space, name } => vec![
            "demo".to_owned(),
            "open".to_owned(),
            name.clone(),
            "--workspace".to_owned(),
            space.to_string(),
        ],
    }
}

fn ended(status: ExitStatus, arguments: &[String]) -> Result<()> {
    if !status.success() {
        bail!("{} ended with {status}", printed(arguments));
    }
    Ok(())
}

fn printed(arguments: &[String]) -> String {
    let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
    format!("{SHOAL} {}", arguments.join(OsStr::new(" ")).display())
}

#[cfg(test)]
mod tests;
