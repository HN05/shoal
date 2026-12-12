use std::{os::unix::process::CommandExt as _, path::Path};

use anyhow::Result;

use super::here::innermost_place;
use crate::env::Environment;

/// Mark the place this process, which inherited `env`, runs in as waiting
/// for its agent's rerun from the state directory `state`, where the place
/// would end with this process: in a session nested in another host's
/// place, that session. Returns whether it did; the process then leaves a
/// shell there with [`leave_shell_for_rerun`].
pub async fn mark_place_for_rerun(state: &Path, env: &Environment) -> Result<bool> {
    let Some((host, place)) = innermost_place(env) else {
        return Ok(false);
    };
    let Some(places) = host.places() else {
        return Ok(false);
    };
    places.await_rerun(state, &place, env).await
}

pub fn leave_shell_for_rerun() -> anyhow::Error {
    eprintln!("shoal: the agent restarts here once its space is ready");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let mut shell = std::process::Command::new("/bin/sh");
    crate::env::hand_down(&mut shell);
    let error = shell.args(["-c", "exec \"${SHELL:-/bin/sh}\" -l"]).exec();
    anyhow::Error::new(error).context("leave a shell for the agent")
}
