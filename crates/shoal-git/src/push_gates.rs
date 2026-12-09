use std::{os::unix::fs::PermissionsExt, path::Path};

use anyhow::{Context, Result};

use crate::{
    env,
    paths::{Paths, PathsExt},
    shell,
    workers::{Worker, internal_command},
};

const HELPER: &str = "git-remote-shoal";

const SYSTEM_CONFIG: &str = "gitconfig";

#[derive(Debug, Default)]
pub struct Launch {
    gate: Option<Gate>,
}

#[derive(Debug)]
struct Gate {
    config: crate::push_gate::SystemConfig,
    directory: tempfile::TempDir,
}

impl Launch {
    pub async fn prepare(paths: &Paths, worktree: &Path) -> Result<Self> {
        let Some(config) = crate::push_gate::SystemConfig::of(worktree).await? else {
            return Ok(Self::default());
        };
        Ok(Self {
            gate: Some(Gate {
                config,
                directory: write_helper(paths)?,
            }),
        })
    }

    /// The gate's system config file includes the one the child's
    /// environment named so far.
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
