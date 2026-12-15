use std::{collections::BTreeMap, ffi::OsString, path::Path};

use anyhow::Result;
use tokio::process::Command;

use super::Hook;
use crate::{
    env::{self, Environment},
    model::{RepositoryPart, Space},
    paths::Paths,
};

fn apply_identity<P: RepositoryPart>(
    command: &mut Command,
    space: &Space<P>,
    (paths, env): (&Paths, &Environment),
) {
    env::apply_space_identity(command, &space.into(), paths, env);
    match space.worktree() {
        Some(worktree) => command.env(env::WORKSPACE_PATH, &worktree.path),
        None => command.env_remove(env::WORKSPACE_PATH),
    };
}

pub(super) fn command<P: RepositoryPart>(
    hook: Hook<'_>,
    space: &Space<P>,
    executable: &Path,
    (paths, env): (&Paths, &Environment),
    configured_env: &BTreeMap<String, OsString>,
) -> Result<Command> {
    let mut command = Command::new(executable);
    apply_identity(&mut command, space, (paths, env));
    env::without_inherited_secrets(command.as_std_mut(), env);
    command
        .current_dir(hook.kind().directory().path(
            space.workdir.path(),
            match hook {
                Hook::PostRemove(checkout) => checkout,
                _ => space.workdir.path(),
            },
        ))
        .env(env::HOOK, hook.kind().as_str())
        .env_remove(env::AGENT)
        .env_remove(env::AGENT_EXIT_CODE)
        .env_remove(env::AGENT_EXIT_COMPLETE)
        .env_remove(env::DONE_CHOICE)
        .env_remove(env::REVIEW_MARKS)
        .env_remove(env::RESOURCE_LEASE)
        .env_remove(env::SCOPE_TOKEN)
        .env_remove(env::OUTPUT)
        .env_remove(env::EXECUTION_ID)
        .env_remove(env::RESERVED_PORT_ENV)
        .env_remove(env::SECRET_ENV)
        .env_remove(env::SECRET_TOOLS);
    env::apply_configured(&mut command, configured_env);
    apply_event(&mut command, hook)?;
    Ok(command)
}

fn apply_event(command: &mut Command, hook: Hook<'_>) -> Result<()> {
    if let Hook::PostResourceAcquire(lease) | Hook::PreResourceRelease(lease) = hook {
        command.env(env::RESOURCE_LEASE, serde_json::to_string(lease)?);
    }
    if let Hook::PostReady(marks) = hook {
        command.env(env::REVIEW_MARKS, serde_json::to_string(marks)?);
    }
    if let Hook::PostDone(completion) = hook {
        command.env(
            env::DONE_CHOICE,
            if completion.cleanup {
                "cleanup"
            } else {
                "keep"
            },
        );
    }
    if let Hook::PostAgentExit {
        agent,
        exit_code,
        complete,
    } = hook
    {
        command
            .env(env::AGENT, agent)
            .env(
                env::AGENT_EXIT_CODE,
                exit_code.map(|code| code.to_string()).unwrap_or_default(),
            )
            .env(
                env::AGENT_EXIT_COMPLETE,
                if complete { "true" } else { "false" },
            );
    }
    Ok(())
}
