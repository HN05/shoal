use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::Starting;
use crate::{
    agent::Agent,
    client::connection::CommandPaths,
    client::preparation::{self, Preparing, Unprepared},
    following::error,
    hosting,
    model::{Workspace, Worktree},
    preparation::{SetUp, follow, settle_setup},
    protocol::{
        ConfigTarget,
        operations::{Preparation, Prepared, StartedWorkspace},
    },
    terminal::Owner,
};

pub async fn follow_preparation(
    starting: &impl Starting,
    workspace: Workspace,
    operation: String,
    agent: Option<Agent>,
) -> Result<Option<Workspace>> {
    let started = StartedWorkspace {
        operation: Some(operation),
        workspace: Box::new(workspace),
        reused: false,
        entry: None,
        warnings: Vec::new(),
    };
    let preparing = Preparing::follow(starting.caller().paths, started).await?;
    // JSON output reports the workspace once the agent starts, or its
    // waiting entry instead.
    let named = starting.json();
    let finished = finish_workspace(starting, preparing, agent.as_ref(), named).await?;
    Ok(finished.map(|Prepared { workspace, .. }| *workspace))
}

/// When the start `named` it, reports only its agent. Enters the workspace
/// unless `agent` takes the terminal.
pub async fn finish_workspace(
    starting: &impl Starting,
    preparing: Preparing<'_, CommandPaths>,
    agent: Option<&Agent>,
    named: bool,
) -> Result<Option<Prepared>> {
    let reused = preparing.reused();
    let Some(SetUp {
        workspace,
        post_setup,
        agent: entry,
    }) = followed_setup(starting, preparing).await?
    else {
        return Ok(None);
    };
    // The post-setup hook may change how the agent launches, so the shell's
    // destination waits for it; a failed hook starts no agent.
    let (prepared, post_setup) = match post_setup {
        Some(result) => (
            Prepared {
                workspace: Box::new(workspace),
                agent: entry,
            },
            result,
        ),
        None => prepare_after_setup(starting, workspace, reused).await?,
    };
    let workspace = &prepared.workspace;
    if !named {
        starting.prepared(workspace, reused)?;
    }
    let starts = agent.filter(|_| post_setup.is_ok());
    enter_worktree(starting, (&workspace.id, workspace), starts).await?;
    post_setup?;
    Ok(Some(prepared))
}

/// A failed setup leaves its agent waiting in the queue, as its preparation
/// queued it; a retry runs what follows setup with it.
async fn followed_setup(
    starting: &impl Starting,
    preparing: Preparing<'_, CommandPaths>,
) -> Result<Option<SetUp>> {
    let retry = Preparation {
        setup: true,
        post_setup: !preparing.reused(),
        ..Default::default()
    };
    let paths = starting.caller().paths;
    let prepared = follow(paths, starting, preparing).await?;
    settle_setup(paths, starting, prepared, Some(retry)).await
}

/// The post-setup hook runs unless the workspace was `reused`.
async fn prepare_after_setup(
    starting: &impl Starting,
    workspace: Workspace,
    reused: bool,
) -> Result<(Prepared, Result<()>)> {
    let steps = Preparation {
        post_setup: !reused,
        ..Default::default()
    };
    let caller = starting.caller();
    let paths = caller.paths;
    let env = crate::env::without_secrets(caller.env);
    let preparing = preparation::prepare(paths, (&workspace, None), steps, env).await?;
    let ended = follow(paths, starting, preparing).await?;
    Ok(match ended {
        Ok(prepared) => (prepared, Ok(())),
        Err(Unprepared {
            workspace, failure, ..
        }) => {
            let agent = None;
            (Prepared { workspace, agent }, Err(error(failure)))
        }
    })
}

/// Enters `worktree`, where `agent` of `space` starts.
pub async fn enter_worktree(
    starting: &impl Starting,
    (space, worktree): (&SpaceId, &Worktree),
    agent: Option<&Agent>,
) -> Result<()> {
    if enters(starting, space, agent).await?
        && !hosting::enter_directory(
            starting.caller().paths,
            &worktree.path,
            starting.caller().env,
        )?
    {
        starting.not_integrated();
    }
    Ok(())
}

/// An agent that runs in a session this terminal attaches to leaves the shell
/// where it was, as detaching returns to that shell rather than to the
/// workspace.
async fn enters(starting: &impl Starting, space: &SpaceId, agent: Option<&Agent>) -> Result<bool> {
    let caller = starting.caller();
    if !hosting::follows_caller(caller) {
        return Ok(false);
    }
    let Some(chosen) = agent else {
        return Ok(true);
    };
    let target = ConfigTarget::Space(SpaceSelector::id(space));
    let settings = crate::settings::of(caller.paths, target).await?;
    Ok(!crate::launch::runs_in_session(
        chosen, &settings, caller.env,
    ))
}

/// If `with_agent`, its agent waits in the queue for a retried setup, and the
/// place opened for it hosts the workspace meanwhile.
pub async fn unprepared(
    starting: &impl Starting,
    workspace: &Workspace,
    with_agent: bool,
) -> Result<i32> {
    let owner = Owner::Workspace(&workspace.id);
    let name = workspace.name.as_str();
    hosting::host_space(starting.caller(), owner, with_agent, name).await?;
    Ok(1)
}

/// JSON output reports it once prepared. The caller's own terminal gets its
/// shell back.
pub async fn shell_in(starting: &impl Starting, workspace: &Workspace) -> Result<i32> {
    starting.report_json(workspace.clone().into())?;
    let caller = starting.caller();
    let owner = Owner::Workspace(&workspace.id);
    hosting::host_space(caller, owner, false, workspace.name.as_str()).await?;
    hosting::open_shell(caller, &workspace.path).await
}
