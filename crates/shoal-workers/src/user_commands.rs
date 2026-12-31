//! Commands the user runs in a worktree through a space that runs none: space
//! 0 or a chat. Shoal registers no such command, so each is an untracked
//! process of theirs.
use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result};
use shoal_core::execution::{exit_code, run_in_terminal};

use crate::{caller::Caller, model::Space};

/// Run `command` in the worktree of `space`, as it acts there, with the `[env]`
/// of the worktree's repository.
pub async fn run(caller: Caller<'_>, space: Space, command: Vec<OsString>) -> Result<i32> {
    let (program, args) = command.split_first().context("a command is required")?;
    // Space 0 has no temporary directory and a chat's is its agent's, so the
    // user's own stays in effect.
    let space = Space {
        tmp_dir: None,
        ..space
    };
    let environment = crate::settings::repository_environment(caller.paths, &space).await?;
    let mut process = tokio::process::Command::new(program);
    crate::env::hand_down(process.as_std_mut());
    process.args(args).current_dir(space.workdir.path());
    crate::env::apply_configured(&mut process, &environment);
    let status = run_in_terminal(process, caller.env)
        .await
        .with_context(|| format!("run {}", Path::new(program).display()))?;
    Ok(exit_code(status))
}
