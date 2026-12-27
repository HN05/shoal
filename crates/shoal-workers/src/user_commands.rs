//! Commands the user runs in a worktree they have access to as space 0. Shoal
//! registers no command as space 0, so each is an untracked process of theirs.
use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result};
use shoal_core::execution::{exit_code, run_in_terminal};

use crate::{caller::Caller, model::Space};

/// Run `command` in the worktree of `user`, space 0 as it acts there, with the
/// `[env]` of its repository.
pub async fn run(caller: Caller<'_>, user: Space, command: Vec<OsString>) -> Result<i32> {
    let (program, args) = command.split_first().context("a command is required")?;
    // The daemon keeps no temporary directory for space 0, so the user's own
    // stays in effect.
    let user = Space {
        tmp_dir: None,
        ..user
    };
    let environment = crate::settings::configured_environment(caller.paths, &user).await?;
    let mut process = tokio::process::Command::new(program);
    crate::env::hand_down(process.as_std_mut());
    process.args(args).current_dir(user.workdir.path());
    crate::env::apply_configured(&mut process, &environment);
    let status = run_in_terminal(process, caller.env)
        .await
        .with_context(|| format!("run {}", Path::new(program).display()))?;
    Ok(exit_code(status))
}
