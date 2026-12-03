//! Holding the `git push` of a process that acts as a space, such as a
//! tracked agent or a seed build's step, for approval, or refusing it, as
//! the space's `push` permission says. Fetches keep their URLs. See
//! `docs/design/permissions.md`.
use std::{os::unix::fs::PermissionsExt, path::Path};

use anyhow::{Context, Result};

use crate::{
    env, git,
    paths::{Paths, PathsExt},
    shell,
    workers::{Worker, internal_command},
};

/// The remote helper the rewritten URLs reach.
const HELPER: &str = "git-remote-shoal";

/// The gate's system config file, beside the helper.
const SYSTEM_CONFIG: &str = "gitconfig";

/// The push gate a launch gives its process's Git, if any.
#[derive(Debug, Default)]
pub struct Launch {
    gate: Option<Gate>,
}

/// The system config file with the push URL rewrites, and the directory
/// that holds it and the remote helper they reach.
#[derive(Debug)]
struct Gate {
    config: git::push_gate::SystemConfig,
    directory: tempfile::TempDir,
}

impl Launch {
    /// The gate for the remotes of the repository at `worktree`.
    pub async fn prepare(paths: &Paths, worktree: &Path) -> Result<Self> {
        let Some(config) = git::push_gate::SystemConfig::of(worktree).await? else {
            return Ok(Self::default());
        };
        Ok(Self {
            gate: Some(Gate {
                config,
                directory: write_helper(paths)?,
            }),
        })
    }

    /// Put the helper first on the child's PATH, and have its Git read the
    /// gate's system config file, which includes the one its environment,
    /// over `env`, which the wrapper inherited, names so far.
    pub fn apply(
        &self,
        command: &mut tokio::process::Command,
        env: &crate::env::Environment,
    ) -> Result<()> {
        let Some(gate) = &self.gate else {
            return Ok(());
        };
        env::prepend_path(command, gate.directory.path().as_os_str());
        let file = gate.directory.path().join(SYSTEM_CONFIG);
        gate.config.apply(command, &file, env)
    }
}

/// The helper: a launcher that hands Git's arguments to this binary.
fn write_helper(paths: &Paths) -> Result<tempfile::TempDir> {
    let directory = paths.push_gate_directory()?;
    std::env::join_paths([directory.path()]).with_context(|| {
        format!(
            "the push helper cannot go on PATH from {}",
            directory.path().display()
        )
    })?;
    let words = internal_command(paths, false, Worker::PushGate)?
        .into_iter()
        .map(|word| {
            word.into_string()
                .map_err(|word| anyhow::anyhow!("{} is not UTF-8", word.to_string_lossy()))
        })
        .collect::<Result<Vec<_>>>()?;
    let path = directory.path().join(HELPER);
    let invocation = shell::quote(&words);
    std::fs::write(&path, format!("#!/bin/sh\nexec {invocation} \"$@\"\n"))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(directory)
}
